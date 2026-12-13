# Unread floating-point exception flags

Status: Built. Which groups a retail build drops depends on the census of that image, which no run has printed yet.
Code: `crates/recompiler/analyze/src/fpfacts.rs` (`fp_facts`), `crates/recompiler/emit/src/lib.rs` (`Codegen::for_image`, `FpForms`), `crates/runtime/recomp/src/lib.rs` (`image_codegen`). Tests: `crates/recompiler/analyze/src/fpfacts.rs` (unit), `crates/recompiler/emit/src/fp_unread_tests.rs`, `crates/recompiler/emit/tests/native_sse.rs` (`unread_flag_forms_match_the_authority_on_results`), `crates/recompiler/emit/tests/native_x87.rs` (`unread_flag_forms_match_the_authority_but_pe_and_c1`), `crates/runtime/runtime/tests/generated.rs` (`unread_fp_flag_forms_are_known_and_never_mixed`).
Switch: `H2_FP_DEAD_FLAGS` (on; `0` keeps every flag exact), listed in [switches.md](../../runtime/switches.md).

The native SSE and x87 fast paths ([sse-native.md](sse-native.md),
[x87-native.md](x87-native.md)) spend most of their work beyond the
guards on rebuilding exception state the host does not give them: MXCSR's
sticky PE, and the x87 PE flag and C1. A census of the whole image decides,
per group, whether any code the image can run reads that state. Where none
does, the generated C calls forms of the same operations that compute the
same results and leave the group's bits alone. The rule that must hold:
register and memory results are bit-identical to the exact forms, and the
bits that differ are ones no live guest code can observe.

## How it works

1. `analyze::fpfacts::fp_facts` decodes the claimed instructions
   (`fpstats::decode`) and finds the live functions: the entry point,
   every function an aligned or unaligned 32-bit word anywhere in the
   image points into (immediates included), and every function a live one
   branches, calls or falls into. Instructions no function owns are live.
2. For each live store of the state it follows the stored bits forward
   on every path (`scan`, a taint walk over GPRs, EFLAGS and memory cells):
   `stmxcsr` for MXCSR bits 0-5, and `fnstsw`, `fnstenv` and `fnsave` for
   status bits 5 and 9. The bits may be moved, pushed and popped, masked
   off by `and`, tested by `test` or `and` under an immediate that excludes
   them, loaded by `sahf` (which takes neither PE nor C1), and stored back
   into MXCSR with `ldmxcsr`. Anything else that could see one is an
   observer (`Why::Read`): a branch on flags they fed, a call while they
   live anywhere but dead stack, a return with them in EAX, EDX, EBX, ESI,
   EDI, EBP or memory the caller can see, an address computed from them, a
   load that may alias a cell holding them. A path it cannot follow (an
   indirect jump, an undecoded target, the step limit) is `Why::Lost`.
3. Each live control load must keep every exception masked, by the
   census's value resolution (`fpstats::resolve_mem`): `ldmxcsr` all of
   `0x1f80`, `fldcw` all of `0x3f`. A constant, an unwritten global or a
   saved value whose masks pass through all qualify; anything else is
   `Why::Unmask`. On x87 an unmasked PE with the flag set raises #MF at the
   next instruction, so such a load reads PE. `frstor`, `fldenv` and
   `fxrstor` load a control word from memory and always count.
4. `fxsave` keeps both groups (`Why::WholeState`), and so does any
   unclaimed code byte that decodes as a store or load of either state
   (`Why::Unclaimed`): the fallback interpreter could run it.
5. `Codegen::for_image` sets `FpForms { sse, x87 }` from the two lists
   when `H2_FP_DEAD_FLAGS` allows it. `recomp::image_codegen` does this for
   `h2 build` and `h2 emit` and prints the decision; `h2 fpstats` prints
   the observers by kind.
6. With `FpForms::sse` the emitter (`emit::c`) writes `H2_SSE_RUN_NF` for
   the ten native SSE operations. `h2sn_*_nf` (h2sse_native.h) runs the
   fast path on a copy of MXCSR with PE set, so it skips the PE
   reconstruction and, on x86-64, takes the packed instruction; the copy's
   PE dies with it. The integer authority still gets the guest's MXCSR and
   computes every flag it raises. With `FpForms::x87` the emitter
   (`emit::x87::stmt`) calls `h2x87n_arith_nf` and `h2x87n_unary_nf`
   (h2x87_native.h): the same guards and result, no error term, no
   status write.

`rcpps`, `rcpss`, `rsqrtps` and `rsqrtss` keep their software tables in
both forms: hosts disagree on the hardware estimates.

## Interfaces

| Module feature | Bit | Selected by | Runtime |
|---|---|---|---|
| `H2GEN_FEATURE_SSE_FLAGS_UNREAD` | 256 | the census and `H2_FP_DEAD_FLAGS`; 0 in a build with `H2_SSE_NATIVE=0` | accepted; one dispatch refuses mixing (`RegistrationError::MixedFpFlags`) |
| `H2GEN_FEATURE_X87_FLAGS_UNREAD` | 512 | the census and `H2_FP_DEAD_FLAGS`; 0 in a build with `H2_X87_NATIVE=0` | the same |

- `analyze::fpfacts::FpFacts`: `mxcsr` and `x87`, the observers by
  address and kind; `mxcsr_flags_unread()`, `x87_flags_unread()`.
- `emit::Codegen::fp_dead_flags` (the switch) and `emit::Codegen::fp`
  (the forms). The Debug text, which the dylib stamp and the emit receipt
  record, names `fp_dead_flags: false` when the switch is off. The forms
  are a pure function of the image and the generator sources, which both
  keys already hold.
- `runtime::generated::FEATURE_SSE_FLAGS_UNREAD`,
  `FEATURE_X87_FLAGS_UNREAD`, `FEATURES_FP_FLAGS`.

## Rules and limits

- Function boundaries follow the MSVC x86 conventions: a caller reads
  EAX, EDX and the callee-saved registers after a return, not ECX or
  EFLAGS, and stack below ESP at a call or return is dead. Hand-written
  code that returns a value in ECX or EFLAGS breaks the rule.
- Code made at run time, and code reached only through a computed
  address that no word in the image holds, are outside the census.
- The operand-range guards stay: they keep NaN selection, denormals and
  overflow on the authority, whose results the host does not reproduce
  bit for bit.
- The other SSE operations (`comiss`, `cmpss`, `minss`, conversions) run
  the integer authority in both forms and keep their flags.
- A snapshot or lockstep peer built with the other form has different
  MXCSR PE or x87 PE/C1 bits from the same guest code. The dylib stamp
  differs, and one dispatch refuses mixed modules.
- The Cranelift tier (`crates/recompiler/clif`) calls the exact helpers
  and declares no features, so its state differs from a C module with
  either bit set in these bits only.
- The collision rewrite's environment histogram
  (`sim_collision::World::observe_environment`) counts whole MXCSR values,
  so its counts split differently under the `_nf` forms.

## Evidence

- **Test.** `a_read_modify_write_of_mxcsr_leaves_the_flags_unread`,
  `mxcsr_returned_in_eax_is_read`, `testing_a_sticky_flag_is_a_read`,
  `an_indirect_reader_keeps_the_flags`,
  `an_mxcsr_load_that_may_unmask_keeps_the_flags`,
  `a_compare_through_the_status_word_leaves_pe_and_c1_unread`,
  `reading_pe_from_the_status_word_keeps_it`,
  `a_control_word_load_is_checked_for_masks` (fpfacts.rs).
- **Test.** `sse_arithmetic_skips_pe_only_where_nothing_reads_mxcsr` and
  `x87_arithmetic_skips_pe_and_c1_only_where_nothing_reads_them`
  (fp_unread_tests.rs): from a synthetic image to C, the `_nf` forms
  appear only without a reader, and the registry declares them.
- **Test.** `unread_flag_forms_match_the_authority_on_results`
  (native_sse.rs) and `unread_flag_forms_match_the_authority_but_pe_and_c1`
  (native_x87.rs): random and edge operands, every other bit of state
  equal to the authority's.
- **S.** The retail census ([fp-census.md](../notes/fp-census.md))
  puts x87 PE readers (`fnstsw ax; and ax, 20h`, `fnstsw m16`) and
  `fnsave`/`frstor` in CRT code and the `_control87` `fldcw` of a
  computed word, so the x87 group is likely kept on retail unless those
  functions are dead. `h2 fpstats` on the disc shows it.

## Not verified

- Which groups the retail image drops, and the frame time it saves.
- That the retail image's `stmxcsr` read-modify-write sequences pass the
  scan.

## Related

- [sse-native.md](sse-native.md), [x87-native.md](x87-native.md): the fast paths and their exact flag reconstruction.
- [FLOAT.md](../float.md) and [fp-census.md](../notes/fp-census.md): the census this builds on.
- [block-clock-imprecise-faults.md](../../runtime/block-clock-imprecise-faults.md): the other module features that change what state a module leaves.
