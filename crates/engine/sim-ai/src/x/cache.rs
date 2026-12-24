//! `x::cache`: the resource cache (an lruv hash, `13e1a0`). Its calls touch the cache's own block and its
//! hash proc, which no store mirrors, so they go through [`super::call_level`]: no store moves around
//! them (`engine::ai_update::callees` declares them `level`).

use super::call_level;
use crate::cx::AiCx;
use crate::entry::{Mem, Reg, Slot};

/// `13e270` (`ebx` a cache, `eax` a key, stack 0 a pointer to the element's data, one word; `ret 4`): puts the data in
/// the cache under the key; whether it did (`al`).
pub async fn hash_table_add(cx: &mut AiCx<'_>, cache: u32, key: u32, data: u32) -> bool {
    let mut mem = [Some(Mem::new(Slot::Stack(0), &[data]))];
    call_level(cx, 0x13e270, &[(Reg::Ebx, cache), (Reg::Eax, key)], &[0], &mut mem).await.eax as u8 != 0
}

/// `13e2d0` (`edi` a cache, stack 0 a key; `ret 4`): the element for the key, as a pointer to its record (the data at
/// `+0xc`), zero when there is none.
pub async fn hash_table_find_internal(cx: &mut AiCx<'_>, cache: u32, key: u32) -> u32 {
    call_level(cx, 0x13e2d0, &[(Reg::Edi, cache)], &[key], &mut []).await.eax
}

/// `13e320` (`edi` a cache, stack 0 a key; `ret 4`): takes the key's element out of the cache; whether there was one
/// (`al`).
pub async fn hash_table_remove(cx: &mut AiCx<'_>, cache: u32, key: u32) -> bool {
    call_level(cx, 0x13e320, &[(Reg::Edi, cache)], &[key], &mut []).await.eax as u8 != 0
}
