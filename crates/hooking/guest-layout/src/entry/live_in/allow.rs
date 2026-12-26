//! Registers the live-in table lists for a callee that a Rust call may
//! leave unset (docs/recompiler/locate/locate.md, "Live-in check"). The
//! analysis over-reports: a `push`/`pop` save, a `push ecx` that only
//! reserves a slot an x87 store fills, a partial write (`mov bl, ..`)
//! read back only in part, or a register handed to a callee that in turn
//! only saves it, all count as reads. Each entry says why, from the guest
//! code: `LOCATE_DUMP=<hex>` on the boot disc test `guest_call_live_in`
//! writes a function's instructions, its callees' live in and its row.
//! The generator feeds these to the analysis, so a caller that reaches the
//! register only through the listed function loses it too; it fails on an
//! entry whose registers the analysis no longer lists.

#[allow(unused_imports)]
use super::{EAX, EBX, ECX, EDI, EDX, ESI};

/// Registers of `callee` a Rust call may leave unset, and why.
#[derive(Clone, Copy, Debug)]
pub struct NotNeeded {
    pub callee: u32,
    pub regs: u8,
    pub why: &'static str,
}

const fn n(callee: u32, regs: u8, why: &'static str) -> NotNeeded {
    NotNeeded { callee, regs, why }
}

/// By callee.
#[rustfmt::skip]
pub(super) const NOT_NEEDED: &[NotNeeded] = &[
    n(
        0x000158f0,
        ESI | EDI,
        "esi: push esi at 0x158f0 saves it; mov esi,[ecx*4+43E8A8h] at 0x15909 writes it before any read; pop esi at 0x15978/0x159a4; edi: push edi at 0x158f7 saves it; mov edi,eax at 0x1593c writes it before any read (0x3fde00 at 0x15931 reads only eax/edx); pop edi at 0x15973/0x1599f",
    ),
    n(
        0x000159b0,
        ESI | EDI,
        "esi: push esi at 0x159b4 saves it; mov esi,[edx*4+43E8A8h] at 0x159b5 writes it right after; edi: push edi at 0x159bc saves it; mov edi,eax at 0x159ed writes it before 0x2d09c0 (0x159fd) or any read",
    ),
    n(
        0x00015a60,
        ESI | EDI,
        "esi: push esi at 0x15a60 saves it; mov esi,[ecx*4+43E8A8h] at 0x15a61 writes it right after; edi: push edi at 0x15a68 saves it; mov edi,eax at 0x15aa2 writes it before any read",
    ),
    n(
        0x00015b10,
        ESI | EDI,
        "esi: push esi at 0x15b10 saves it; mov esi,[eax*4+43E8D8h] at 0x15b11 writes it right after; edi: push edi at 0x15b18 saves it; mov edi,eax at 0x15b25 writes it before any read. The entry edi does reach 0x2d09c0 (0x15b20), which only saves it (push/pop edi around rep stos at 0x2d0a34/0x2d0a45). 0x2d09c0's own callee 0x2d152f lists edi only under 'maybe' (unresolved)",
    ),
    n(
        0x0001e110,
        EDI,
        "edi: push edi at 0x1e113 saves it; mov edi,[468758h] at 0x1e174 writes it before 0x13e1a0 (0x1e1a7), the only callee that reads edi. 0x3312cc (0x1e128/0x1e14b) has live in []; pop edi at 0x1e1ac",
    ),
    n(
        0x00030830,
        EAX,
        "eax: 0x30830 reads it only as ah or al after a write: lahf at 0x30892, 0x3094b, 0x30a42, 0x30b64, 0x30b6d, 0x30bb5 and 0x30bc7 write ah before each test ah,44h; mov al,[esp+38h] at 0x30984 and mov al,[esp+3Ch] at 0x30b73 write al before test al,al; mov eax,1 at 0x30bcd and xor eax,eax at 0x30be2 are full writes; no call in the function. Retail's caller 0x4f969 sets ecx, edx, ebx and esi and pushes three words, not eax",
    ),
    n(
        0x000501e0,
        EAX,
        "eax: 0x501e0 reads it only through ah: lahf at 0x50243 and 0x5030b write ah before each test ah,44h (0x50244, 0x5030c); the later mov eax,[ecx+14h] at 0x50507 is a full write; no other eax/al/ax use, no call in the function. Retail's caller 0x4f8c3 sets only al (mov al,[esp+20E4h] at 0x4f8b0)",
    ),
    n(
        0x00059890,
        EBX | ESI | EDI,
        "ebx: push ebx at 0x5989e saves it; only bl is used (xor bl,bl 0x5989f, mov bl,1 0x598d6, mov al,bl 0x598de), pop 0x598e0; callees 0x59bd0 (push 0x59bd7, xor ebx 0x59bdd) and 0x65770 (push 0x65771, mov ebx,[edi+7650h] 0x65772) write it before reading; esi: 0x59890 never touches esi; its callees save it and write it before reading: 0x59bd0 (push 0x59be1, writes at 0x59c32 or 0x59c98 on every path) and 0x65770 (push 0x65778, mov esi,[edi+10h] 0x65779); edi: push edi at 0x598a3 saves it; mov edi,eax at 0x598a4 writes it before any read",
    ),
    n(
        0x0005a220,
        EBX,
        "ebx: push ebx at 0x5a22f saves it; only bl is used (0x5a230, 0x5a24a, test 0x5a2b4), pop 0x5a2c2",
    ),
    n(
        0x00063fb0,
        EAX,
        "eax: 0x63f00 (live in []) is called first; then al/eax are written (0x63fbc, 0x63fc7) and the tail callee 0x5b2c0 writes al/eax (0x5b2d3, 0x5b320, 0x5b382) before reading; entry eax reaches only the return value",
    ),
    n(
        0x000a7870,
        EBX | ESI | EDI,
        "ebx: push ebx at 0xa7932 saves it and mov ebx at 0xa7933 writes it before the loop reads it; the entry value reaches only 0xb5830 (call at 0xa791f), which saves ebx (0xb5836) and writes bl (0xb5842) or ebx (0xb5884) before reading it; esi: push esi at 0xa78a0 saves it and xor esi,esi at 0xa78b9 writes it before any read; the early exit at 0xa7963 never touches esi; edi: push edi at 0xa78a1 saves it and every own read follows a write (0xa78dd, 0xa7940); the entry value reaches only 0xb57d0 (0xa78d8), whose own code doesn't read edi, and 0xb5830 (0xa791f), which saves it (0xb583c) and writes it (0xb583d)",
    ),
    n(
        0x000b6f10,
        ESI | EDI,
        "esi: push esi at 0xb6f2a saves it; the loop writes it at 0xb6f40 and the skip path at 0xb6f88, both before any read; edi: push edi at 0xb6f2f saves it; the loop writes it at 0xb6f5b (lea edi,[ecx+edx*4]); the loop-skipped path (jle 0xb6f88) writes it at 0xb6f8e (or edi,-1); the callees 0xbc470/0x109580 only get it after those writes",
    ),
    n(
        0x000b75a0,
        EBX | ESI | EDI,
        "ebx: push ebx at 0xb75a3 saves it and xor ebx,ebx at 0xb75aa writes it before any read; the arguments are eax, ecx and edx (optional vectors) and [esp+4]; esi: push esi at 0xb75a5 saves it and xor esi,esi at 0xb75a8 writes it before any read; edi: push edi at 0xb75ae saves it and mov edi,[esp+38h] at 0xb75af writes it before any read",
    ),
    n(
        0x000b7b40,
        EBX,
        "ebx: push ebx at 0xb7b46 saves it; mov ebx,ebp at 0xb7b6c writes it before the call to 0x108a40; on the path that skips 0xb7b6c (the 0xb7b60 jump), the entry value reaches only 0x146bf0 (0xb7bcf), which saves ebx (0x146c00) and writes bl before reading it; or ebx,-1 at 0xb7c49/0xb7c91 writes it before every later read",
    ),
    n(
        0x000bdb60,
        EBX | ESI | EDI,
        "ebx: push ebx at 0xbdb60 saves it; mov ebx,edx at 0xbdb6e writes it before any read or call (the first call is 0xbdb72, live in eax edi); esi: push esi at 0xbdb66 saves it; mov esi,eax at 0xbdb6c writes it before any read or call; edi: push edi at 0xbdb67 saves it; mov edi,ecx at 0xbdb68 writes it before any read or call. Retail's caller (0xbd7a5..0xbd907) sets eax, ecx and edx and pushes three words",
    ),
    n(
        0x000beb30,
        EBX,
        "ebx: push ebx at 0xbeb35 saves it; setne bl at 0xbeb6b writes bl, and only bl is read (0xbeb6e, 0xbeb70, 0xbec4c, 0xbec5f); the full write at 0xbebca comes before [ebx+14h] at 0xbec1a; the recursive call at 0xbeb95 has the same shape",
    ),
    n(
        0x000bdef0,
        EBX | ESI | EDI,
        "ebx: push at 0xbdef7, mov ebx,[edx+eax+8] at 0xbdf21; esi: push at 0xbdf11, mov esi,[ecx+ebp+8] at 0xbdf12. edi: push at 0xbdf37; the early-call path writes it at 0xbdf44 then 0xbdf78 before call 0x1d44f0 at 0xbdf7f; the path skipping that call writes it with lea edi,[esi+30h] at 0xbdfc5 before any use. bounds_entry's only semantic argument is the stack object",
    ),
    n(
        0x000be8e0,
        EBX | ESI | EDI,
        "esi: push at 0xbe90d, mov esi,[ecx+edx+8] at 0xbe90e; ebx: push at 0xbe92b, movsx ebx,word [eax+126h] at 0xbe92c. edi: push at 0xbe958; its first loop writes it with mov edi,[ebp+0Ch] at 0xbe9a0 before the first call at 0xbe9bc; the next loop initializes it with xor edi,edi at 0xbea08. Paths skipping either loop do not read its entry value. change_colors_entry takes only the stack object",
    ),
    n(
        0x000bf380,
        EBX,
        "ebx: push at 0xbf38a saves it; every active-mode path writes BL with xor bl,bl at 0xbf3b5, 0xbf410 or 0xbf424 before test bl,bl at 0xbf470. Subsequent own uses are BL only (mov bl,1 at 0xbf48a and xor bl,bl at 0xbf4c5); the high bytes are preserved and restored by pop ebx at 0xbf4d7, 0xbf4ef or 0xbf501. The indirect pass callbacks take three or six stack arguments; EBX is not a callback argument. The replacement collect_entry likewise uses the entry high bytes only to preserve the callback register frame",
    ),
    n(
        0x000cb500,
        EBX | ESI | EDI,
        "ebx: push at 0xcb50a, mov ebx,[eax+14h] at 0xcb52e; esi: push at 0xcb513, mov esi,[eax+44h] at 0xcb524; edi: push at 0xcb51b, lea edi,[eax+eax*2] at 0xcb51c. All three are written in the entry block before any operational read, branch or call; their entry values are only saved and restored",
    ),
    n(
        0x000cd0c0,
        EBX | ESI | EDI,
        "ebx: push ebx at 0xcd0cb saves it; the entry value reaches only 0xcd6a0 (0xcd12e), whose own code reads only edx; mov bx at 0xcd13b is then read only as bx/bl until the full writes at 0xcd265, 0xcd2d7, 0xcd351 and 0xcd36b; 0xcd7b0 (0xcd250) saves ebx and does xor bl,bl (0xcd7c3); esi: push esi at 0xcd0d1 saves it and lea esi at 0xcd0ec writes it before any read; edi: push edi at 0xcd0d2 saves it and mov edi,[esp+68h] at 0xcd0d3 writes it before any read",
    ),
    n(
        0x000cd6a0,
        EBX | ESI | EDI,
        "ebx: push at 0xcd6a8, mov ebx,[ecx+edx+8] at 0xcd6e0; esi: push at 0xcd6b0, mov esi,[edi+44h] at 0xcd6bb; edi: push at 0xcd6b4, mov edi,[4E0300h] at 0xcd6b5. All are written before any operational read, branch or call. EDX is the genuine weapon argument and is not excluded",
    ),
    n(
        0x000cd7b0,
        EBX | ESI | EDI,
        "esi: push at 0xcd7b4, mov esi,[esp+4Ch] at 0xcd7b5; edi: push at 0xcd7b9, mov edi,[esp+4Ch] at 0xcd7ba, both before any call. ebx: push at 0xcd7b3; xor bl,bl at 0xcd7c3 writes the only part read (0xcd835, 0xcd839, 0xcd87e), before xor ebx,ebx at 0xcd949 or full writes at 0xcd9f1, 0xcdb05, 0xcdb13. Before those full writes, only 0xcd6a0 receives the entry high bytes (call 0xcd7c5); that callee saves EBX and writes it at 0xcd6e0 before reading it. The early return uses only BL at 0xcdea0 and restores EBX at 0xcdea2",
    ),
    n(
        0x000cdeb0,
        EBX | ESI | EDI,
        "ebx: push ebx at 0xcdec4 saves it; or ebx,-1 at 0xcded5 writes it before any read; esi: push esi at 0xcded4 saves it; movsx esi,di at 0xcdf10 writes it before any read; edi: push edi at 0xcdedc saves it; mov edi,eax at 0xcdf04 writes it before any read. All paths reach those writes before the only call (0xcd6a0 at 0xcdf2d); pop edi/esi/ebx at 0xcdfda/0xcdfdb/0xcdfe0 restore the saves. The arguments are the four stack words (ret 0x10 at 0xcdfe4), not the saved registers",
    ),
    n(
        0x000cea70,
        EBX | ESI | EDI,
        "ebx: push at 0xcea70, mov ebx,ecx at 0xcea73; esi: push at 0xcea72, mov esi,[ecx+ebp+8] at 0xcea97, before any read or call. edi: push at 0xcea75; mov di,dx at 0xcea76 writes the low word; movsx edi,di at 0xceaac or 0xceac6 writes the whole register before any own full read. Only 0x10ca80 and 0x10cd50 receive the entry high word before that: the former is replaced by set_unit_entry (EAX and stack unit only), and the latter saves EDI at 0x10cd69 and writes it at 0x10cd6a before reading. EAX/ECX/EDX remain genuine inputs",
    ),
    n(
        0x000d5de0,
        ECX,
        "ecx: sub esp,70h at 0xd5de0 does not read it; mov ecx,[esp+74h] at 0xd5de3 overwrites the entire register with the stack object argument before any use or call (the first call is 0xd5b60 at 0xd5e08). The typed replacement update_entry likewise takes its object from cx.arg(0), not entry ECX",
    ),
    n(
        0x000d6c80,
        EBX | ESI | EDI,
        "ebx, esi, edi: after and esp,0FFFFFFF8h, push ebx/esi/edi at 0xd6c92-0xd6c94 save them; mov edi,[ebp+8] at 0xd6c95, mov esi,[eax+ecx+8] at 0xd6ca2 and lea ebx,[edi+24h] at 0xd6cf9 write them before any read and before the first call (0xbb050 at 0xd6d09); pop at 0xd6e57-0xd6e59. The walk's own reads (0xd6d8f, 0xd6e30, 0xd6eca, 0xd6f7d) are the local [esp+18h], written at 0xd6d1d, read with an ESP range that covers the saved slots",
    ),
    n(
        0x000f06e0,
        EBX | ESI,
        "ebx: push ebx at 0xf06e0 saves it (pop 0xf0739/0xf074e); or ebx,-1 at 0xf06e6 sets it to -1 before every use (cmp [esi+6],bx 0xf06eb, cmp cl,bl 0xf0717, the 1c7100 call 0xf0733), and 0xf0746 mov ebx,esi sets it for 1c7200; esi: push esi at 0xf06e1 saves it; mov esi,[esp+14h] at 0xf06e2 (the record argument) writes it before any read",
    ),
    n(
        0x00111650,
        ECX | EBX | ESI | EDI,
        "ecx: 0x111656 mov ecx,[esp+84h] (the unit argument) is the first instruction after sub esp, so it is written before any read; ebx: push ebx at 0x11165d saves it; 0x111676 mov ebx,[edi+edx+8] writes it in the entry block before any read; pop at 0x112057; esi: push esi at 0x11165f saves it; 0x111682 movsx esi,[ebx+33Eh] writes it in the entry block before any read; pop at 0x112053; edi: push edi at 0x111667 saves it; 0x111668 lea edi,[eax+eax*2] writes it before any read; pop at 0x112052",
    ),
    n(
        0x00115b10,
        EBX,
        "ebx: push at 0x115b79 saves it; xor ebx,ebx at 0x115b7a precedes all loop reads. Before that, the only call is 0x20a9a0 at 0x115b42; that callee saves EBX at 0x20a9c3, initializes BL at 0x20a9d9, and writes full EBX at 0x20a9f6 before any full read. Failure paths use BL only. EAX remains the genuine object input",
    ),
    n(
        0x00115c70,
        EBX | EDI,
        "ebx: push ebx at 0x115cbb saves it and xor ebx,ebx at 0x115cbc writes it before the loop reads it (0x115cc3); pop at 0x115cfa; the other paths never touch ebx; edi: push edi at 0x115cb4 saves it and xor edi,edi at 0x115cb5 writes it; 0x115cbe mov edi,edi is alignment padding; pop at 0x115d04",
    ),
    n(
        0x00119280,
        ECX,
        "ecx: push ecx at 0x119280 only reserves a stack slot; fistp at 0x119342 writes the slot before mov cx,[esp+8] reads it back (the analysis does not model x87 stores)",
    ),
    n(
        0x00123550,
        EBX | ESI,
        "ebx: push ebx at 0x123559 saves it; xor ebx,ebx at 0x123568 writes it before the call to 0x13d370 and every read; esi: push esi at 0x12355a saves it; mov esi,eax at 0x12356f writes it before any read; the entry esi reaches only 0x13d370, which saves it (push esi 0x13d392) and writes it (mov esi,eax 0x13d395) before any read; pop at 0x12359e/0x12359f and 0x1235a1/0x1235a4. The walk's own reads (the stores at 0x12358e-0x123598, addressed from 0x13d370's result) are 0x13d370's stack-argument dependency, unbounded (its frame index at 0x13d461 has no bound), mapped onto the saved slots",
    ),
    n(
        0x001237e0,
        EBX | ESI | EDI,
        "ebx: push ebx at 0x1237e0 saves it; mov ebx,esi at 0x1237e5 writes it before any read; esi: push esi at 0x1237e1 saves it; mov esi,eax at 0x1237e2 writes it before any read; edi: push edi at 0x1237e4 saves it; mov edi,[esi+0Ch] at 0x1237fc writes it; before that the entry edi reaches only 0x123680 and 0x16ba40, whose live in lists no edi; pop at 0x12389f-0x1238a3. The walk's own reads follow 0x1234a0's call to 0x13d370, whose unbounded stack-argument dependency is mapped onto the saved slots",
    ),
    n(
        0x00123c20,
        ECX | EDX | EBX,
        "ebx: push ebx at 0x123c25 saves it; xor bl,bl at 0x123c56 writes bl, after which only bl is read (0x123c58, 0x123c5e, 0x123cbb, 0x123cda, 0x123d10); pop ebx at 0x123d16; ecx, edx: mov ecx,944h at 0x123c64 and mov edx,[4E6094h] at 0x123c94 write them before any read; the calls before that (0x2d15da at 0x123c32 and 0x123c48) are stack-argument kernel thunks that read neither. The callees are the stack-argument copies 0x2d15da and 0x3203e0. Retail's driver (0x137cd0, call eax at 0x137cda) sets no register for a row's callback",
    ),
    n(
        0x000bab40,
        EBX | ESI | EDI,
        "ebx: push ebx at 0xbab44 saves it and mov ebx,[esp+0Ch] at 0xbab45 writes it before any read; esi: push esi at 0xbab55 saves it and lea esi at 0xbab56 writes it; edi: push edi at 0xbab7b saves it and mov edi,[esp+1Ch] at 0xbab7c writes it, before the first call (0x10aac0 at 0xbab8e). The arguments are the three stack words (ret 0Ch), no register",
    ),
    n(
        0x000bc820,
        EDX | EBX | ESI | EDI,
        "edx: mov edx,[ecx+44h] at 0xbc826 writes it before any read or call; esi: push esi at 0xbc82d saves it and lea/mov esi at 0xbc83d writes it; edi: push edi at 0xbc82e saves it and mov edi,[esp+30h] at 0xbc82f writes it; ebx: the entry value is never read: push ebx at 0xbc890 saves it and lea ebx at 0xbc891 writes it, and on the paths that skip that, every callee (0xbc5e0, 0xbd090, 0x108cd0, 0xbdef0, 0xbef30, the recursion at 0xbc937) takes the handle on the stack or in edi/esi and saves ebx before writing it. The argument is the handle, one stack word (ret 4)",
    ),
    n(
        0x000bd090,
        EBX | ESI | EDI,
        "ebx, esi, edi: push at 0xbd096, 0xbd098 and 0xbd099 save them; mov esi at 0xbd0ac, mov ebx,[esi+ecx+8] at 0xbd0ba and mov edi,edx at 0xbd0fc write them before the first call (0x1d3920 at 0xbd1a7 or 0xe1670 at 0xbd18c). The argument is the handle, one stack word",
    ),
    n(
        0x000ddfb0,
        EBX,
        "ebx: push ebx at 0xddfce saves it; xor bl,bl at 0xddfcf writes bl, after which only bl is read (cmp [eax+44h],bl at 0xddfff, mov al,bl at 0xde074); the callee 0xe4050 (0xde067) takes eax only and never touches ebx. esi is the object (mov ecx,esi at 0xddfb0), set by retail's caller",
    ),
    n(
        0x0010dc70,
        EBX,
        "ebx: push ebx at 0x10dc73 saves it; xor bl,bl at 0x10dcb4 writes bl, after which only bl is read (mov bl,1 at 0x10ddb2, mov al,bl at 0x10dde7, 0x10de24); no call in the function. eax (the unit) is the argument",
    ),
    n(
        0x0010eef0,
        ECX | EBX | ESI | EDI,
        "ecx: push ecx at 0x10eef0 only reserves the slot [esp+10h] that 0x10f630 fills through edx (0x10efab); mov ecx,eax at 0x10eefd writes it before any read; ebx: push at 0x10eef1, mov ebx,[esi+ecx*4+8] at 0x10ef08 writes it; esi: push at 0x10eef3, mov esi,[esi+44h] at 0x10eefa writes it; edi: push at 0x10ef21, mov edi,7000101h at 0x10ef22 writes it, all before the first call (0x10f630 at 0x10efb3, 0x1ce180 at 0x10f025, which get edx/esi and ecx/edx/edi as written here). The arguments are eax, dl and one stack word (ret 4)",
    ),
    n(
        0x001c4b00,
        ESI | EDI,
        "esi: push esi at 0x1c4b35 saves it and lea esi at 0x1c4b36 writes it; edi: push edi at 0x1c4b05 saves it and lea edi at 0x1c4b06 writes it, both before the first call (0x1d1c10 at 0x1c4b46, which needs esi as written here). eax (the object) and ebx (the velocity block, tested at 0x1c4bb6/0x1c4bff) are real inputs; the other two arguments are stack words (ret 8)",
    ),
    n(
        0x001d1c10,
        ECX | EBX,
        "ecx: push ecx at 0x1d1c10 only reserves the byte [esp+0Fh] that 0x30bc40 fills (0x1d1c28..0x1d1c2d); mov ecx,[eax+edi+40h] at 0x1d1c24 writes ecx before the call; ebx: push ebx at 0x1d1c14 saves it and xor bl,bl at 0x1d1c16 writes bl, after which only bl is read (mov al,bl at 0x1d1c44, 0x1d1c51). esi (the component) is the real input",
    ),
    n(
        0x001e55d0,
        ECX | EDX | EBX | ESI | EDI,
        "ecx, edx: lea ecx,[ebx+24h] at 0x1e55f2 and mov edx,[eax] at 0x1e55f0 write them before any read or call; ebx: push at 0x1e55dc, mov ebx,eax at 0x1e55dd writes it; esi, edi: push at 0x1e55e5/0x1e55e6, mov edi,[ebp+0Ch] at 0x1e55e7 and mov esi,[edx] at 0x1e5623 write them, before the first call. eax (the output) is the input; the other two arguments are stack words",
    ),
    n(
        0x001e5a60,
        ESI | EDI,
        "esi: push esi at 0x1e5a60 saves it and mov esi,ecx at 0x1e5a61 writes it; edi: push edi at 0x1e5a63 saves it and mov edi,eax at 0x1e5a64 writes it, before every read and call. eax, ecx and ebx (the state, read at 0x1e5a81) are the inputs",
    ),
    n(
        0x001ec500,
        EBX,
        "ebx: push ebx at 0x1ec500 saves it; xor bl,bl at 0x1ec50e writes bl, after which only bl is read (mov al,bl at 0x1ec569); the callee 0x11c5b0 (0x1ec560) saves ebx and writes bl (0x11c5b1) before reading it. edi (the object, read at 0x1ec51c) is the input",
    ),
    n(
        0x001792b0,
        EAX | EDX | EBX | ESI | EDI,
        "eax, edx: mov eax,[4EA93Ch] at 0x1792b0 and mov edx,[4E3B44h] at 0x1792bb write them before any read; esi, edi: push at 0x1792c2/0x1792c3, mov edi,[esp+1Ch] at 0x1792c4 and mov esi,edi at 0x1792c8 write them, before the first call (0x179020 at 0x1793a9); ebx: push ebx at 0x1792ff saves it; mov bl,1 at 0x179368 or xor bl,bl at 0x179384 writes bl on every path to the reads (test bl,bl at 0x1793be, 0x1793e6), and no call reads the entry ebx. The arguments are the two stack words (ret 8)",
    ),
    n(
        0x000123b0,
        ECX,
        "ecx: both paths write it before any use: the mode-3 path does mov cl,al at 0x123c2, and sbb ecx,ecx at 0x123c9 reads it only to cancel it (0 or -1 by the carry); the other path's mov ecx,eax at 0x123d8 is a full write; the callees 0x330310/0x330339 push ecx only to reserve stack slots",
    ),
    n(
        0x0012c770,
        EAX,
        "eax: mov ax,[ebp+0Eh] at 0x12c775 is a partial write and only ah is tested (0x12c779/0x12c782). Every later use writes eax first (or eax,-1 at 0x12c790, mov eax,[esp+14h] at 0x12c7ec, mov eax,ebx at 0x13d836 in the callee). The early return at 0x12c80f is a void ret 4",
    ),
    n(
        0x00137f70,
        ESI | EDI,
        "esi: push esi at 0x137f70 saves it; xor esi,esi at 0x137f74 writes it before any read and before the first call (0x12be90 at 0x137f80); edi: push edi at 0x137f71 saves it; mov edi,eax at 0x137f72 writes it before any read; pop at 0x137f93/0x137fa1/0x137fcf. The walk's own read at 0x137f91 (cmp esi,edi after 0x137fe0) is that callee's stack-argument dependency mapped onto the saved slots",
    ),
    n(
        0x0013d370,
        EBX | ESI | EDI,
        "ebx, esi, edi: push ebx at 0x13d381, push esi at 0x13d392 and push edi at 0x13d3e3 save them; xor ebx,ebx at 0x13d3b1, mov esi,eax at 0x13d395 and mov edi,[ebp+3Ch] at 0x13d3e4 write them before any read; every path to the unresolved call eax at 0x13d4c7 and to the callees 0x13d320, 0x13d830 and 0x16b840 runs through those writes; pop at 0x13d42e-0x13d431 and 0x13d809-0x13d80c. Its three arguments are on the stack (ret 0Ch). The walk lists them as maybe through the call eax",
    ),
    n(
        0x00146e30,
        EBX | ESI | EDI,
        "esi: push at 0x146e38 saves it before xor esi,esi. The existing-pool exit only restores it. Construction saves edi and ebx at 0x146e44 and 0x146e4a, then overwrites them at 0x146e5a and 0x146e62 before use. After pop ebx at 0x146f69 only 0x1c4590 sees it and saves it before mov ebx,[eax+0Ch] at 0x1c45a8",
    ),
    n(
        0x00148044,
        EBX,
        "ebx: push ebx at 0x148044 saves it. xor bl,bl at 0x148045 then only bl is read (test bl,bl 0x148086, mov al,bl 0x148092); pop ebx at 0x148094. The upper 24 bits do pass on into 0x236299 (0x14808d), which saves ebx at 0x23629f, sets it with xor ebx,ebx at 0x236339 on one path, and on the 0x2362e6→0x23639d path reaches 0x1896c0 (sound play; no dump) as (entry & ~0xff)",
    ),
    n(
        0x0014cdd0,
        EBX | ESI,
        "ebx: before the write at 0x14ce9b the only use is the call at 0x14ce7a to 0x1ca670, which calls 0x1ca2d0, which does not read ebx (see 0x1ca2d0 below); push 0x14ce9a saves; lea ebx,[ebx] at 0x14ceaa is a no-op; esi: push esi at 0x14cdd8 saves it; mov esi,[4E8C20h] at 0x14cdd9 writes it before any read",
    ),
    n(
        0x0014f2e0,
        EBX | ESI | EDI,
        "ebx: push ebx at 0x14f2ee saves it; lea ebx,[eax+eax*2] at 0x14f336 or lea ebx,[esp+1Ch] at 0x14f37b writes it before any read or call that reads it (0xb8540 at 0x14f356 comes after 0x14f336); esi: push esi at 0x14f2f0 saves it; mov esi,[esp+128h] at 0x14f2f1 writes it before any read; edi: push edi at 0x14f312 saves it; mov edi,[ebp+34h] at 0x14f31a, or on the other path mov edi,eax at 0x14f396, writes it; before 0x14f396 the entry edi reaches only 0x14f040 and 0x14ef00, whose live in lists no edi; pop at 0x14f6c5-0x14f6ca and 0x14f6d8-0x14f6db. The walk's own reads come from the stack-argument dependency of a callee with an unbounded argument span, mapped onto the saved slots",
    ),
    n(
        0x001508e0,
        EBX | ESI,
        "ebx: push ebx at 0x15090e saves it; mov ebx,[4E0300h] at 0x15090f writes it before any read; the early-exit path 0x150903 never touches ebx; esi: push 0x150937 saves it; entry esi does reach the call to 0xbb050 at 0x150954, but 0xbb050 writes esi (0xbb155/0xbb1ad) before reading it; its only earlier callee is 0x14a5b0 (0xbb0e4), which writes esi at 0x14a5c8 before any read; esi is written at 0x150959 after the call",
    ),
    n(
        0x001697c0,
        EBX | ESI | EDI,
        "ebx: push ebx at 0x1697cb saves it and mov ebx,[esp+44Ch] at 0x1697cc writes it before any read; esi: push esi at 0x1697e1 saves it and or esi,-1 at 0x16980a writes it before any read; edi: push edi at 0x1697e2 saves it; mov di at 0x169803 is then read only as di (0x169820, 0x16982b, 0x16985e, 0x169999, 0x1699bb); the upper bits reach only 0x1de630 (0x16987c), whose own code reads only eax; full writes at 0x169ae5, 0x169c2f and 0x169c53 come before every 32-bit read, including 0x244980 at 0x169c71, which does read [edi]",
    ),
    n(
        0x00174420,
        ECX | EBX,
        "ecx: mov ecx,ebp at 0x17443d writes it before the first read (the call to 0x1751d0 at 0x17443f); no earlier instruction reads ecx; ebx: push 0x1745b0 and pop 0x174923 save and restore it; bl is written at 0x1745f6/0x17479b/0x17482b/0x17482f before every test bl, and only bl is read. Of the callees that get the full ebx, 0x165010 rewrites bl (xor bl,bl at 0x165019) and reads only bl; 0x40e30 passes it to 0x1bf50, which has no dump but whose port (render/light_gather/items.rs Lod::level) takes only the shader and the pixel size",
    ),
    n(
        0x00176cb0,
        EBX,
        "ebx: push ebx at 0x176d56 saves it; mov ebx,ecx at 0x176d67 writes it before any read or call that takes ebx (0x179e80, 0x174420)",
    ),
    n(
        0x00199a57,
        EAX,
        "eax: eax reaches only 0x592f0 (live in []) and 0x19a728 (which does not read it, see below); or eax,-1 at 0x199a8a writes it before the tail jump to 0x19a0af",
    ),
    n(
        0x0019a0af,
        EBX | ESI | EDI,
        "ebx: inferred two calls deep: 0x19a0af never touches ebx; 0x641a0 saves it (push 0x641a0) and uses only bl (0x641a1, 0x641d0, 0x641dd); 0x65770 writes it at 0x65772; 0x5b490 and 0x74aa0 are not dumped and are not given ebx as an argument; edi: 0x641a0 saves it (push 0x641b1) and writes it (xor edi,edi 0x641b2) before 0x5b490, 0x74aa0 and 0x65770; the path at 0x641aa skips edi; 0x121040 does not touch it; esi: push esi at 0x19a0af saves it; mov esi,eax at 0x19a0b0 writes it before any read; the walk's own read at 0x19a0b9 (al from 0x641a0) is that callee's stack-argument dependency mapped onto the saved esi slot",
    ),
    n(
        0x0019a2ce,
        EBX,
        "ebx: push ebx at 0x19a2d4 saves it; bl is written at 0x19a364 or 0x19a368 on every path to test bl,bl at 0x19a3e9; ebx is zeroed (0x19a3ef, 0x19a447) before the 0x19a951 calls and test ebx at 0x19a4a4",
    ),
    n(
        0x0019a6f2,
        EBX | EDI,
        "ebx: inferred two calls deep: push ebx at 0x19a6f6 saves it; only bl is used (0x19a6f9, 0x19a70f, 0x19a722); 0x63ff0 saves it (push 0x63ff0), uses only bl, and gives 0x5bf10 xor ebx,ebx (0x64034); 0x5b790 is not dumped; edi: inferred two calls deep: neither 0x19a6f2 nor 0x63ff0 touches edi; it passes on to 0x5b790 and 0x5bf10 (not dumped), and 0x63ff0 gives both their session in ecx/edx and esi (0x64017, 0x64038), never in edi",
    ),
    n(
        0x0019a728,
        EAX | EBX | ESI | EDI,
        "eax: eax is written at 0x19a73a, or reaches 0x64060, which calls 0x63f00 (live in []) and writes al/eax (0x64071, 0x6407d, 0x6408e) before reading; or ax,0FFFFh at 0x19a755 feeds 0x19a76d eax derived from 0x64060's return, not the entry value; ebx: inferred two calls deep: push ebx at 0x19a728 saves it; only bl is used (0x19a72e, 0x19a74b, 0x19a767); 0x64060 saves it (push 0x64060), uses only bl, and gives 0x5bf10 xor ebx (0x640ca); 0x5b9d0 and 0x5b8e0 are not dumped; esi: push esi at 0x19a729 saves it; mov esi,[esp+0Ch] at 0x19a72a writes it before any read; edi: 0x19a728 never touches edi; every callee writes it first: 0x19d620 (0x19d636), 0x64060 (push 0x64076, xor 0x64077, the path at 0x6406f skips edi), 0x19a76d via 0x64100 (xor 0x64112); 0x120e40 does not touch it",
    ),
    n(
        0x0019a76d,
        EBX | ESI | EDI,
        "ebx: inferred two calls deep: push ebx at 0x19a76d saves it; only bl is used (0x19a776, 0x19a78a); 0x64100 saves it (push 0x64100), uses only bl, and gives 0x5bf10 xor ebx (0x64138); 0x5bc10 is not dumped; edi: 0x19a76d never touches edi; 0x64100 writes it (push 0x64111, xor 0x64112, the path at 0x6410a skips edi); 0x19a728 does not read it (above); esi: push esi at 0x19a76e saves it; mov esi,eax at 0x19a76f writes it before any read; the walk's own read at 0x19a77a (bl from 0x64100's al) is that callee's stack-argument dependency mapped onto the saved slots",
    ),
    n(
        0x0019a78e,
        EBX | ESI | EDI,
        "ebx: push ebx at 0x19a78e saves it; xor ebx,ebx at 0x19a790 writes it before any read; esi: push esi at 0x19a78f saves it; mov esi,eax at 0x19a793 writes it before any read; edi: inferred two calls deep: 0x19a78e never touches edi; 0x19a2ce writes it (xor 0x19a386, which every read of edi follows); 0x19a8d0 does not touch it; 0x64900 passes it on to 0x5bf10 (not dumped) with the session in ecx (0x64911) and ebx set (0x64942)",
    ),
    n(
        0x0019a864,
        EBX | ESI | EDI,
        "ebx: inferred two calls deep: 0x19a864 never touches ebx; 0x19a6f2 and 0x19a728 do not read it (above); 0x120e70 saves it (push 0x120e7f) and writes it at 0x120eb4; 0x212c20, called before that write, is not dumped; esi: push esi at 0x19a86d saves it; mov esi,[51098Ch] at 0x19a86e writes it; after pop esi at 0x19a8a1 the only callees are 0x19a728 (which writes it at 0x19a72a) and 0x19d220 (live in []); edi: inferred two calls deep: 0x19a864 never touches edi; 0x19a6f2 (above); 0x120e70 saves it (push 0x120e81) and writes it at 0x120ea9 or 0x120f1b, except at 0x212c20 (not dumped); 0x19a728 writes it before reading",
    ),
    n(
        0x001a22b4,
        ESI,
        "esi: push esi at 0x1a22b4 saves it and xor esi,esi at 0x1a22bf writes it. Before that, entry esi only reaches 0x1a224e, which reads none itself and passes esi to 0x373b6a. That is CRT _CIfmod (no dump; its arguments are on the x87 stack, guest-layout points.rs:1816 and entry.rs:628), and as MSVC CRT code it keeps esi callee-saved",
    ),
    n(
        0x001a47b1,
        ECX,
        "ecx: push ecx at 0x1a47b4 only reserves the out slot [ebp-4]; 0x18e2b0 (0x1a47c8, 0x1a47e9) is handed its address (lea eax,[ebp-4]) and stores the block there (mov [ecx],eax at 0x18e32a) on the path that returns al=1; when both calls fail, and dword ptr [ebp-4],0 at 0x1a47f2 writes it; mov eax,[ebp-4] at 0x1a47f6 reads it only after one of those. The entry ecx reaches callers only as this return value (0x1a47fd, then 0x22fa30 and 0x22f9bf, which test it)",
    ),
    n(
        0x001b1f70,
        EBX | ESI | EDI,
        "ebx: push ebx at 0x1b1f84 saves it and mov ebx,edi at 0x1b1f8d writes it before any read; esi: push esi at 0x1b1f85 saves it and mov esi,[ebp+0Ch] at 0x1b1f86 writes it before any read; edi: push edi at 0x1b1f89 saves it and mov edi,[ebp+8] at 0x1b1f8a writes it before any read",
    ),
    n(
        0x001ca2d0,
        EBX,
        "ebx: push ebx at 0x1ca2f3 saves it; lea ebx,[ebx] at 0x1ca31a is a no-op; bl is written at 0x1ca3e4 before test bl at 0x1ca460; xor ebx,ebx at 0x1ca46b writes it before [ebx+10h] at 0x1ca4ed",
    ),
    n(
        0x001cabc0,
        EBX | ESI | EDI,
        "ebx: push ebx at 0x1cabd1 saves it; mov ebx,800h at 0x1cabdb writes it before any read; esi: push esi at 0x1cabda saves it; lea esi,[eax+ecx] at 0x1cabe0 writes it before any read; edi: push edi at 0x1cabe5 saves it; mov edi,4 at 0x1cabf0 writes it before any read. The function is straight-line, and all writes precede the first call (0x163ba0 at 0x1cabfd). Pop edi/esi/ebx at 0x1cac4f/0x1cac50/0x1cac55 restore the saves; its three arguments are on the stack (ret 0xc at 0x1cac5c)",
    ),
    n(
        0x001cb4c0,
        ECX,
        "ecx: push ecx at 0x1cb4c0 reserves the local output word; lea ecx,[esp+8] at 0x1cb4d8 passes its address to 0x1dd0b0 at 0x1cb4e4. That helper writes the entire word on every return: 0x1dd18d, 0x1dd1a1 or 0x1dd1b5. The first local read (cmp word [esp+6],-1 at 0x1cb4e9) follows that write. Other ECX uses follow lea at 0x1cb4d8 or mov ecx,[esp+0Ch] at 0x1cb4f5; pop ecx at 0x1cb50e/0x1cb515 discards the local. ESI remains the animation block input; EDI supplies the helper's name stack argument",
    ),
    n(
        0x001cb710,
        EAX | EBX | EDI,
        "eax: only al is read before a full write (xor al,al 0x1cb732 / mov al,[esp+0Eh] 0x1cb756, read at 0x1cb752 and 0x1cb75e); every exit path writes eax fully at 0x1cb82e (mov eax,esi) and returns al from [esp+0Eh] (0x1cb909); ebx: push ebx at 0x1cb711 saves it; or ebx,-1 at 0x1cb71d sets it to -1 before every use; pop at 0x1cb90f; edi: push edi at 0x1cb713 saves it; 0x1cb71b mov edi,esi writes it before the first read (0x1cb725); pop at 0x1cb90d",
    ),
    n(
        0x001e3400,
        EBX,
        "ebx: push ebx at 0x1e3400 saves it and xor bl,bl at 0x1e3421 writes the bool that 0x1e22d0 and 0x1e13f0 test as bl (0x1e231a, 0x1e2340; 0x1e13f0 writes bl itself at 0x1e140c); only bits 8–31 of the entry value go on, inside the bool pushed at 0x1e239c",
    ),
    n(
        0x001e34e0,
        ESI,
        "esi: push esi at 0x1e34ec saves it; mov esi,ebx at 0x1e34ed writes it before any read or call",
    ),
    n(
        0x001e35f0,
        ECX | EBX | ESI | EDI,
        "ecx: push ecx at 0x1e35f0 only reserves the slot [esp+10h]; mov [esp+14h],edx at 0x1e3628 (after push edi) writes it before the only read, mov eax,[esp+10h] at 0x1e3640, reached only through 0x1e3634; esi: push esi at 0x1e35f3 saves it; lea esi,[ecx+ebp] at 0x1e3613 writes it before any read; edi: push edi at 0x1e35f4 saves it; mov edi,eax at 0x1e35f5 writes it before any read; ebx: push ebx at 0x1e35f1 saves it; mov bl,1 at 0x1e3616 writes bl, and only bl is read (0x1e36c0, 0x1e36c5); mov ebx,[esi+18h] at 0x1e3622 is a full write; the callees that get the full ebx write it before reading it (0x1e1500: mov ebx,[esp+14h] at 0x1e1509 before its first call; 0x203f60: mov ebx,[esi+44h] at 0x203f82 before its call)",
    ),
    n(
        0x001e6bd0,
        EBX | ESI | EDI,
        "ebx: push 0x1e6c23 saves it; mov bl at 0x1e6c24 writes bl before test bl; xor ebx,ebx at 0x1e6cc8 writes it before any full read or call; esi: push 0x1e6c3b saves it; lea esi,[edi+2] at 0x1e6cca writes it before any read; the jump-table cases (0x1e6d7f, 0x1e6f47) come after it; edi: push 0x1e6c3c saves it; mov edi,eax at 0x1e6c3d writes it before any read; the paths that exit earlier never touch edi",
    ),
    n(
        0x00201520,
        EBX,
        "ebx: push ebx at 0x201559 saves it and mov ebx,eax at 0x20157b writes it before any read; the early exit at 0x201533 comes before the push",
    ),
    n(
        0x00213e30,
        ECX | EDX | EBX,
        "ecx: 0x213e30 writes ecx (lea at 0x213e69) before 0x11c920. Inside 0x214db0 only cl is written (0x214dbb) and only cl is read (cmp [edi+1],cl) until mov ecx,esi at 0x214e1d; 0x214d40, 0xb66f0 and 0x321fa0 don't read ecx; edx: 0x213e30 never reads edx; 0x214db0 writes mov edx,5Ch at 0x214dbd on every path before any use; ebx: push ebx at 0x213e36 saves it; lea ebx,[esp+10Ch] at 0x213e39 writes it before 0x214db0 (0x213e4d) reads it",
    ),
    n(
        0x00213e90,
        ECX | EDX | EBX,
        "ecx: as 0x213e30: lea ecx at 0x213ec9 before 0x11c920; 0x214db0 writes only cl (0x214dbb) and reads only cl, then mov ecx,esi at 0x214e1d; edx: as 0x213e30: 0x214db0 writes edx at 0x214dbd before any use; ebx: same body as 0x213e30: push ebx at 0x213e96, lea ebx at 0x213e99 before 0x214db0",
    ),
    n(
        0x002141f0,
        ESI | EDI,
        "esi: push esi at 0x21420a saves it and mov esi,[55BD04h] at 0x21420b writes the state before the switch at 0x21421b; edi: push edi at 0x214216 saves it; every own read (rep movsd/stosd, push edi, [edi]) follows a write in the same switch case (0x21424d, 0x214261, 0x214274, 0x214306, 0x21438b, 0x214493, 0x214545, 0x214686, 0x2146f9, 0x214798); the entry value reaches only 0x2141d0, 0x2141b0, 0x213d20 and 0x214100, whose own code doesn't read it",
    ),
    n(
        0x0021e4b0,
        ECX | EBX | EDI,
        "ecx: 0x21e4c2 lea ecx,[eax+edx] writes it in the straight-line entry block before any read; ebx: push ebx at 0x21e4c1 saves it; xor bl,bl at 0x21e4eb and mov bl,1 at 0x21e667 are partial writes followed only by bl reads (0x21e6ca, 0x21e6d7, mov al,bl 0x21ead4); full write mov ebx,ebp at 0x21e6e3 before 21f4e0; the failure path into 21eae0 reaches no ebx read (21f290 only uses bl after mov bl,0F8h); edi: push edi at 0x21e4d6 saves it; mov edi,4 at 0x21e4e2 writes it before 163ba0 (which reads edi) and every later read",
    ),
    n(
        0x0021eae0,
        EBX | ESI | EDI,
        "ebx: push ebx at 0x21eae0 saves it; the 21f290 call (0x21eae4) only uses bl after its own mov bl,0F8h; xor ebx,ebx at 0x21eaf1 comes before every read; esi: push esi at 0x21eae2 saves it; written by lea esi,.. at 0x21eb07/0x21eb49 before its reads (0x21eb18, 0x21eb5d); 21f290 and 2ae170 save and write their own esi; pop at 0x21ebad; edi: push edi at 0x21eae3 saves it; 21f290 saves it and does xor edi,edi (0x21f299); written at 0x21eaff/0x21eb3c (xor) and 0x21eb9d (mov edi,47F0D0h) before every read, including the 2ae170 call",
    ),
    n(
        0x0021f290,
        EBX,
        "ebx: push ebx at 0x21f2a9 saves it; mov bl,0F8h at 0x21f2ab is a partial write and only bl is read afterwards (0x21f2d7, 0x21f314, 0x21f335); pop at 0x21f358",
    ),
    n(
        0x002308e0,
        EAX,
        "eax: eax is first written by the 0x19028d and 0x8d7c0 calls (live in []), of which only al is tested; then mov eax,[ebp+0Ch] at 0x2308f9, 0x230941 or 0x2309c6 writes it on every path; 0x22eeee reads only edx",
    ),
    n(
        0x00236299,
        EBX | ESI | EDI,
        "esi: push esi at 0x2362a0 saves it; mov esi,eax at 0x2362a1 writes it before any read; pop esi at 0x2363ac. ebx: push ebx at 0x23629f saves it; xor ebx,ebx at 0x236339 writes it before its first own read (incl ebx at 0x236360, push ebx at 0x23636a); pop ebx at 0x2363ad. Until then the entry ebx reaches only 0x148350 (0x2362a3), whose own code and its one callee 0x1482e8 touch eax, ecx and edx alone, 0x11cae0 (0x2362ec; live in [ecx]) and 0x1896c0 (0x2363a6), which hands it to 0x189fe0 alone: push ebx at 0x189fea saves it and mov ebx,eax at 0x189feb writes it. edi: push edi at 0x2362de saves it; mov edi,[ecx+edx+8] at 0x2362df writes it before any read (test byte ptr [edi],80h at 0x2362e3); pop edi at 0x2363ab",
    ),
    n(
        0x0023643f,
        EBX | ESI,
        "ebx: push ebx at 0x23648a saves it; xor ebx,ebx at 0x2364b2 writes it before own reads; pop ebx at 0x236547. Caveat: the entry ebx reaches 0x163b20 (0x23647c; its own code reads [], all through 0x213f10, no dump) and 0x138110 (0x236492; own code reads [esi] only, then 0x7ad80, no dump). Rust already calls CACHE_STATE 0x163b20 with only eax elsewhere; esi: push esi at 0x23648b, then lea esi,[ebp-1128h] at 0x23648c before 0x138110 reads it; pop esi at 0x236546. The entry esi reaches only 0x163b20 (0x23647c), whose own code reads []",
    ),
    n(
        0x0023bb70,
        EBX,
        "ebx: push ebx at 0x23bb76 saves it and mov bl,1 at 0x23bb77 writes it, after which only bl is read (0x23bc37); 0x1c5210 (0x23bc27) saves ebx (0x1c521c) and writes bl (0x1c536a) before reading it (0x1c53f4)",
    ),
    n(
        0x0024cf66,
        EBX | ESI | EDI,
        "ebx: push ebx at 0x24cfb9 saves it; cvttss2si ebx at 0x24cfdf writes it before any own read; pop ebx at 0x24d6c1. Caveat: the entry ebx reaches 0x122540 (0x24cfcc; its own code reads only eax) → 0x1224c0 (font slot lookup, no dump, live in [ecx ebx]). It also reaches 0x1396c7 (0x24cfda; own code reads only eax and esi, and ebx goes only to 0x2b460 = floor, which takes a stack argument). If someone can dump 0x1224c0, confirm ebx is only saved there; esi: push esi at 0x24cfc3 saves it; lea esi,[ebp-0Ch] at 0x24cfd6 writes it before 0x1396c7 reads it. The only earlier callees, 0x24c80b, 0x13cb40, 0x14de70, 0x161b60 and 0x122540, don't read esi; edi: push edi at 0x24cf7f saves it; mov edi,[ebp+8] at 0x24cf80 writes it before any read (0x24c80b at 0x24cf6f has live in [])",
    ),
    n(
        0x0024d8d3,
        EAX | EDI,
        "eax: no instruction reads entry eax. The first touch is the call to 0x14ddc0 at 0x24d8eb (live in ecx), which writes al (and the full eax at 0x14ddc7). After that eax is the result of 0x14de70 (0x24d8f4) or is written at 0x24d946/0x24d9e2 before each read; edi: push edi at 0x24d8ea saves it. On a record kind other than 0 or 1 (0x24d972 jne 0x24d9d2), entry edi does reach 0x24da18, which passes it to 0x16a040. 0x16a040 is COLLISION_SEGMENT_QUERY: eax start, ecx end, edx ignore_b, plus 3 stack arguments (guest-layout points.rs:477, docs/engine/sim-collision/collision-queries.md:68), so it does not read edi. 0x24da18 itself never reads edi. 0x16a040 has no dump",
    ),
    n(
        0x0024da7d,
        EAX,
        "eax: 0x14ddc0 (0x24da94) writes al at 0x14ddc0 and only al is tested (0x24da99). eax is then written at 0x24dabc (mov eax,edx) or by 0x14de70 (or eax,-1) before the read at 0x24dabe. The ecx==-1 path (0x24da8d→0x24dc35) is a void return",
    ),
    n(
        0x0029dd50,
        EBX,
        "ebx: push ebx at 0x29dd5b saves it and mov bl,1 at 0x29dd95 writes it, after which only bl is read (0x29de15); 0x1697c0 (0x29dd9d) writes ebx at 0x1697cc before reading it",
    ),
    n(
        0x00321aae,
        ECX,
        "ecx: push ecx; push ecx at 0x321ab1/0x321ab2 only reserve the 8-byte slot [ebp-8]. The kernel import thunk 0x3303f3 (jmp [411588h], the system time) fills that slot through the pointer pushed at 0x321ab6, and it is read back at 0x321abc/0x321abf. ecx is written before the next read (0x321abf, 0x321adb)",
    ),
    n(
        0x000b8600,
        EAX | EDI,
        "0xb8603 loads eax from stack argument 1. 0xb8607 and 0xb860d load ecx and edx from the object table. The pushes at 0xb8610, 0xb8627 and 0xb8628 save ebx, esi and edi for the pops at 0xb87a2..0xb87a5. 0xb8624 sets ebx to the header and 0xb8629 loads edi from argument 2. With no second pointer, 0xb8639 sets esi before the calls to 0x11bed0. Both paths load esi at 0xb86c7 before 0xb88e0.",
    ),
    n(
        0x000baeb0,
        EDI,
        "push edi at 0xbaec0 saves it. mov di,[ebp+6] at 0xbaec1 loads the iterator index. inc edi at 0xbaee2 changes the high half only on carry and test bx,bx replaces its flags. Only di is consumed at 0xbaec5, 0xbaf03, 0xbaf0d, 0xbaf20 and 0xbaf2b before pop edi on each exit",
    ),
    n(
        0x000bd970,
        EBX | ESI | EDI,
        "0xbd976 saves ebx and 0xbd977 sets all bits with or ebx,-1. 0xbd97d and 0xbd98c save esi and edi. The jump at 0xbd9d0 skips the loop tail and its mov edi,edi. 0xbd9fe loads esi and 0xbda1c loads edi before any call or use, with the empty loop exiting straight to the restores at 0xbdb48..0xbdb4b.",
    ),
    n(
        0x000cc460,
        EBX,
        "0xcc46d saves ebx. The alignment instruction lea ebx,[ebx] at 0xcc47a has no effect. 0xcc4a9 clears bl on both paths, 0xcc576 optionally sets it to 1 and 0xcc57b returns that byte before 0xcc57d restores ebx. 0xb67a0 and 0x1d0c00 take no ebx. 0x168f40 saves ebx at 0x168f49 and clears bl at 0x168f4f before using it, with a full write at 0x168f8e before any wider use.",
    ),
    n(
        0x000ccff0,
        EBX,
        "0xccffc saves ebx. 0xcd017 sets bl to 0xff with or bl,0xff. Only that byte is compared and stored at 0xcd01a, 0xcd01d, 0xcd05f and 0xcd065. The callees 0xe6900 and 0xccf20 save ebx and overwrite it at 0xe6907 and 0xccf25. 0xcd0b1 restores ebx.",
    ),
    n(
        0x000e3380,
        EBX | ESI | EDI,
        "0xdd424 pushes the object handle and 0xe338f reads that stack argument into ebp. The pushes at 0xe33a0, 0xe340c and 0xe3413 save edi, ebx and esi. Each next instruction replaces the register with the object body (0xe33a1), seat timestamp (0xe340d) or tick (0xe3414) before the first call at 0xe3470. Early exits skip the ebx and esi saves and restores together. The pops at 0xe36f1 to 0xe36f3 restore the saved values.",
    ),
    n(
        0x000e3700,
        ECX | EBX | ESI | EDI,
        "The entry saves ebx, esi and edi at 0xe370c, 0xe3717 and 0xe3718. It loads ecx at 0xe3714, edi at 0xe3719 and esi at 0xe3723 before the first branch. Both arms initialise bl at 0xe376e or 0xe3772. Only bl is tested at 0xe37d3 and 0xe385a before the full ebx load at 0xe389a.",
    ),
    n(
        0x001086e0,
        ECX | EBX,
        "push ecx reserves the result slot. 0x1086e1 loads ecx from the stack argument. 0x10875c passes the slot to 0x1dbc80, which writes it on every exit (0x1dc75e, 0x1dc772, 0x1dc780) before 0x108770 tests it. push ebx at 0x108717 saves it. 0x1cb4c0 clears bl at 0x1cb4c5 and sets ebx before 0x1cb410. Its other callee 0x1dd0b0 sets ebx at 0x1dd0c4. 0x108731 sets bl from al before the test and return. 0x1dbc80 sets ebx at 0x1dbcf0, 0x1c6470 never uses it and 0xb7360 sets bl at 0xb738d",
    ),
    n(
        0x001087c0,
        ECX | EBX,
        "push ecx reserves the result slot. 0x1087c1 loads ecx from the stack argument. 0x10883c passes the slot to 0x1dbc80, which writes it on every exit (0x1dc75e, 0x1dc772, 0x1dc780) before 0x108850 tests it. push ebx at 0x1087f7 saves it. As at 0x1086e0 the callees ignore entry ebx (0x1cb4c5 clears bl, 0x1dbcf0 sets ebx, 0x1c6470 never uses it and 0xb738d sets bl). 0x108811 sets bl from al before the test and return",
    ),
    n(
        0x0010b850,
        EBX | ESI | EDI,
        "0x10b856 loads ecx from [4E0300h]. 0x10b866 saves esi, 0x10b867 loads the stack argument into esi and 0x10b86e copies it into eax. 0x10b8c6 and 0x10b8c7 save ebx and edi for 0x10c843..0x10c845. The first call 0x10b360 only saves the incoming pair before writing ebx at 0x10b379 and edi at 0x10b430. The main path sets edi at 0x10b8eb and ebx at 0x10b90a. The 0x10c217 branch sets ebx at 0x10c240 for 0xb8d30 (ecx, ebx) and edi at 0x10c269 for rep movsd. Paths skipping these writes only reach the restores or 0x30bf0 (eax).",
    ),
    n(
        0x0010f430,
        EBX | ESI | EDI,
        "The saves at 0x10f43a, 0x10f452 and 0x10f462 immediately precede the assignments of ebx from eax at 0x10f43b and of esi and edi from the object offsets at 0x10f453 and 0x10f463. All three assignments precede the first branch and call.",
    ),
    n(
        0x00114330,
        ECX | EBX | ESI | EDI,
        "push ecx reserves the output slot for 0x1dbc80, written on each exit at 0x1dc75e, 0x1dc772 or 0x1dc780. The code reloads ecx at 0x114331, saves esi and edi immediately before setting them at 0x114347 and 0x114357, and saves ebx at 0x1143a4 before loading 0x803f at 0x1143b8. The earlier call to 0x1dbc80 sets its own ebx at 0x1dbcf0.",
    ),
    n(
        0x00114c60,
        EBX,
        "0x114c63 loads ecx from [4E0300h] before any use. 0x114c6c saves ebx for 0x114e54. Only bl is used, set to 1 at 0x114d00 before the first call and all four stores at 0x114d77, 0x114daf, 0x114dec and 0x114e20. 0x20b140 has only eax live in and 0x1891d0, 0x20d220, 0x20d570 and 0x20fd50 overwrite ebx at 0x1891da, 0x20d22d, 0x20d574 and 0x20fd51 respectively.",
    ),
    n(
        0x0013bfc0,
        ECX,
        "both paths zero cl before storing it (xor cl,cl at 0x13bfd0 or 0x13bfdc). Only cl is used for the stores at 0x13bfd2..0x13bfd8 or 0x13bfde..0x13bfe1. No calls",
    ),
    n(
        0x0013c780,
        EAX,
        "0x13c7ae tests the AL result of 0x147d13 (cleared at 0x147d16). The bar path loads eax at 0x13c7d4 and the loop loads AX at 0x13c860 before sign extension at 0x13c871. edi is saved at 0x13c786 and loaded at 0x13c787. The bar path sets esi, eax, ecx and edx at 0x13c820–0x13c82a. 0x13ccf0 sets BL at 0x13cd03/17 and 0x13c050 uses no ebx (0x52040 saves it at 0x5205e and loads it at 0x52161). The loop sets ebx at 0x13c84f and ecx, edx and esi at 0x13c874/7c/8b before any call. Even the null path to 0x13cf00 calls 0x13cbf0 first, which sets eax, BL, edx and ecx at 0x13cbfc/cc04/cc3c/cc48 and sets esi/edi before string operations. The two push ecx at 0x33039d/e reserve output slots addressed at 0x3303a3/a7. 0x13cf00 sets esi at 0x13cf34 and ebx at 0x13cf96. Its earlier font lookup 0x1224c0 takes ecx and sets esi at 0x1224f9 before 0x120ce0 saves ebx and clears BL at 0x120ce9",
    ),
    n(
        0x0014b360,
        EAX,
        "xor al,al at 0x14b360 defines the byte stored at 0x14b36c. The success path sets al at 0x14b3ef before the optional store at 0x14b409. No calls or wider eax reads before ret at 0x14b40c. The caller consumes only al",
    ),
    n(
        0x0014f820,
        EBX | ESI | EDI,
        "0x14f82f, 0x14f83e and 0x14f83f save ebx, esi and edi. 0x14f840 sets edi from edx and 0x14f860 sets ebx from eax before any use. The only call before 0x14f8a1 sets esi to 0xfffd is 0x151c10 at 0x14f880. It saves esi at 0x151c1f and immediately writes esi from ecx at 0x151c20. The restores are at 0x15028f, 0x1502a7 and 0x1502a9.",
    ),
    n(
        0x0015ed60,
        EBX,
        "0x19f240 takes only esi. The loop saves ebx at 0x15ed9b and clears bl at 0x15edaa before any use. It can set bl at 0x15edc0 and reads just bl at 0x15edd4 and 0x15edd8. The pop at 0x15ee23 restores ebx.",
    ),
    n(
        0x0016cee0,
        EBX,
        "0x16cefb switches through four addresses at 0x16cf90–9f. The apparent bh, edi and ebx operands there are table bytes after ret at 0x16cf8c. esi is saved at 0x16ceed and set to -1 at 0x16ceee. 0x14a280 loads esi/edi at 0x14a284/88 and 0x11bff0 takes only eax. 0x16cfa0 clears BL at 0x16cfb7, sets edi at 0x16cfc1 after 0x1caed0 (eax only), and loads ebx at 0x16d00b before full use. 0x16c2b0 sets edi at 0x16c2b8 and 0x23bc90 sets edi at 0x23bcd2 after 0xcafc0 sets its own ebx/edi at 0xcafd3/cafe0. 0x23bc90 saves ebx at 0x23bd1d and writes it at 0x23bd28",
    ),
    n(
        0x0016e950,
        EBX,
        "The push at 0x16e959 saves ebx. Both paths start with mov bl,1 at 0x16e96f, test only bl at 0x16e991 or 0x16ea0c, and return it in al before popping ebx at 0x16e9b7 or 0x16ea57. The shared callee 0x12dcb0 does not read ebx.",
    ),
    n(
        0x0016ea60,
        EBX,
        "The push at 0x16ea69 saves ebx. The loop flag bl starts at 1 at 0x16ea89, is tested at 0x16eae3 and returned in al at 0x16eb14. No other bits are used. The only callee 0x218850 saves ebx at 0x218857 and loads it from eax at 0x218861 before use. The caller restores ebx at 0x16eb16.",
    ),
    n(
        0x00175c70,
        EAX,
        "xor al,al at 0x175c7c zeroes the only byte used. The six stores at 0x175c7e..0x175ca5 all take al. No calls",
    ),
    n(
        0x0017b8a0,
        EAX,
        "0x17b8ac clears al with xor al,al. Only the zero byte goes to the two valid flags at 0x17b8ae and 0x17b8b1 before ret. The upper bits of eax are unused.",
    ),
    n(
        0x00188980,
        EDX | EBX | ESI | EDI,
        "The null path at 0x18898a returns directly. The call at 0x18898f enters 0x18bb80, which saves ebx, esi and edi and defines them at 0x18bba5, 0x18bb9a and 0x18bba7. Its first iteration has edi=0, so 0x18bbdf writes edx before use. Back in the caller, mov dx,ax at 0x1889af and shl edx,16 at 0x1889ba discard the incoming bits before the second mov dx,ax. The stosd destination is loaded at 0x1889a9 and edi restored at 0x1889c4.",
    ),
    n(
        0x0019c1d0,
        EAX,
        "0x19c1dc clears al with xor al,al. Only the zero byte goes to the two valid flags at 0x19c1de and 0x19c1e1 before ret. The upper bits of eax are unused.",
    ),
    n(
        0x001c7b20,
        EBX,
        "0x1c7b28 saves ebx for the pop at 0x1c7baa. 0x1c7b29 clears bl before the enabled test and all flag stores. The two disposal calls save ebx and initialise it independently at 0x28d9d9 and 0x292e19 or 0x292e25.",
    ),
    n(
        0x001c7bb0,
        EBX | ESI | EDI,
        "The pushes save esi, ebx and edi. The code loads esi from [4F55D0h] at 0x1c7bb4, edi from [51E9D8h] at 0x1c7bcd and ebx from edi at 0x1c7bd3 before any use. After the pops, the tail jump at 0x1c7e5b reaches 0x292f10, which reloads esi at 0x292f11, zeroes edi at 0x292f1e and compares only bx loaded at 0x292f25. Its callee zeroes ebx at 0x2930c7.",
    ),
    n(
        0x001cc0a0,
        ECX | EDI,
        "0x10f54a passes the animation block in esi. The push ecx at 0x1cc0a0 reserves an output slot and 0x1cc0a4 reloads ecx from [4E3B44h]. The first call at 0x1cc0d4 passes the slot to 0x1dbc80, which writes it at 0x1dc75e, 0x1dc772 or 0x1dc780 on every exit before the test at 0x1cc0d9. The push edi at 0x1cc0ad saves the caller's channels pointer. 0x1cc0bc loads edi from the tag index before any use and 0x1cc14a restores it.",
    ),
    n(
        0x001cc3f0,
        EBX | ESI | EDI,
        "The pushes at 0x1cc3f3, 0x1cc3f5 and 0x1cc3f6 save ebx, esi and edi. The code sets edi from ecx at 0x1cc3f7 and esi from edx at 0x1cc402. The first call at 0x1cc42c reaches 0x1cc2f0, which saves ebx and loads it from [esp+8] at 0x1cc2f6. The caller sets ebx with lea ebx,[edi+4] at 0x1cc457 before using it.",
    ),
    n(
        0x001ccda0,
        ESI | EDI,
        "The push at 0x1ccdaf saves esi and or esi,-1 at 0x1ccdb0 sets every bit. After push edi at 0x1cce57 the code defines di from si at 0x1cce91 and uses only that word until mov edi,5 at 0x1ccf4d or a later reload. Mov edi,edi at 0x1ccefe is padding. The intervening callees load edi from the stack at 0x1dc8d2 or zero it at 0x1daed8, and 0x1dd9d0 sets it from edx at 0x1dda05 before use.",
    ),
    n(
        0x001cd070,
        EBX | ESI | EDI,
        "0x1cd077, 0x1cd07d and 0x1cd084 save ebx, esi and edi. The writes at 0x1cd07e (esi = eax) and 0x1cd085 (edi = ecx) precede all uses. The only call before 0x1cd0e4 loads ebx from the stack is 0x1daea0 at 0x1cd0d2. It either returns early or saves ebx at 0x1daeaf and overwrites it at 0x1daeb0.",
    ),
    n(
        0x00278f00,
        ECX | EDX | EBX,
        "Both early exits test only al. The island walk reloads edx at 0x278f51, loads esi from [edx+4] at 0x278f55 and zeroes ecx at 0x278f58. The active and inactive array branches at 0x278f35 and 0x278f44 each load their own world pointer. The code tests only bl after mov bl,[eax+0AEh] at 0x278f67, then sets bl at 0x279025 or 0x27902f. Both object loops define full ebx at 0x2790e7 or 0x279221 before any call. The code zeroes edi at 0x278f88 and 0x2790c1 before use. The pushes of ebx, esi and edi save them for the pops at 0x2792b2, 0x2792a2 and 0x2792a1.",
    ),
    n(
        0x0020a9a0,
        EBX,
        "ebx: push at 0x20a9c3 saves it; xor bl,bl at 0x20a9d9 initializes the only part read on failure (mov al,bl at 0x20aa58/0x20aa60). Success writes full EBX with movsx ebx,word [ecx+116h] at 0x20a9f6 before any full read or call (first call 0xba160 at 0x20aa28). Pops at 0x20aa51/0x20aa5a/0x20aa62 restore it. EAX object and ESI output block remain genuine inputs",
    ),
    n(
        0x002e96a0,
        EBX | ESI | EDI,
        "ebx: push at 0x2e96c1, mov ebx,[ebp+0Ch] at 0x2e96c2; edi: push at 0x2e96c9, mov edi,[ebp+8] at 0x2e96ca; esi: push at 0x2e96c8, mov esi,ecx at 0x2e96cd. Each is written before any operational read or the first call (0x2da4d0 at 0x2e96e5). ECX is the genuine this pointer",
    ),
    n(
        0x002ead90,
        EBX,
        "ebx: push at 0x2ead90 saves it and mov ebx,esp at 0x2ead91 makes it the frame base before any read. Every later use ([ebx+4] at 0x2ead9d, the arguments at [ebx+8] to [ebx+14h], push ebx at 0x2eadbb) reads that base. mov esp,ebx at 0x2eb160 and pop ebx at 0x2eb162 restore the save. The and esp,0FFFFFFF0h at 0x2ead96 hides the save slot from the analysis. The four arguments are on the stack",
    ),
    n(
        0x002ee8b0,
        EBX | ESI | EDI,
        "The pushes at 0x2ee8c8 to 0x2ee8ca save ebx, esi and edi. The code then writes each before any read or call: mov edi,[ebp+0Ch] at 0x2ee8e9, mov esi,[ebp+8] at 0x2ee8ec, mov ebx,[edi] at 0x2ee8f7 (first call 0x2da4d0 at 0x2ee909). The timer branch at 0x2ee8cb uses only eax, ecx and edx. The pops at 0x2eeb38 to 0x2eeb3a restore them. The and esp,0FFFFFFF0h at 0x2ee8b3 hides the save slots from the analysis",
    ),
    n(
        0x002fa2f0,
        EBX | ESI | EDI,
        "esi: push at 0x2fa312, mov esi,ecx at 0x2fa313; edi: push at 0x2fa31b, mov edi,[ebp+0Ch] at 0x2fa349, both before any operational read or call. ebx: push at 0x2fa311; xor ebx,ebx at 0x2fa387 precedes all own reads. The only preceding call (0x2e96a0 at 0x2fa37b) saves EBX at 0x2e96c1 and overwrites it at 0x2e96c2 before any use. ECX remains the genuine agent pointer; the four other arguments are on the stack",
    ),
    n(
        0x0014a6d0,
        EDI,
        "edi: push edi at 0x14a6ea saves it; mov di,[esp+ecx*2+20h] at 0x14a720 writes the low word before all own uses (movsx ecx,di at 0x14a725, store di at 0x14a744, cmp dx,di at 0x14a790). The function makes no calls and never reads the entry high word; pop edi at 0x14a8b3 restores the save before ret 0x1c at 0x14a8d8. EDX's start cluster remains a genuine input",
    ),
    n(
        0x00168f40,
        EBX,
        "ebx: push ebx at 0x168f49 saves it; xor bl,bl at 0x168f4f writes the byte the code uses (mov [esp+1Ch],bl 0x168f56, mov al,bl 0x16918f); mov ebx,[edx+30h] at 0x168f8e writes all of it before any other read; 0x14a280 (0x168f5a) does not touch ebx; pop 0x168f6a and 0x169194",
    ),
];
