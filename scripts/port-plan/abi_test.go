package main

import "testing"

func TestCoverageEntrySignatures(t *testing.T) {
	// Declarations and extra_registers from the step2 coverage export.
	for _, tt := range []struct {
		name, extra, source, want string
	}{
		{
			name: "sub_00012000",
			source: `pub fn sub_00012000<E: From<DivideError> + From<FrameError> + From<TargetError>>(
    ecx: u32,
    edx: u32,
    ebx: u32,
    stack: u32,
    ebp: u32,
    esi: u32,
    edi: u32,
    fs_base: u32,
    host: &mut (impl WordHost<Error = E> + WideMemory),
) -> Result<u32, E> {`,
			want: "h.cpu.eax = oxidised::sub_00012000(input.ecx,input.edx,input.ebx,input.esp,input.ebp,input.esi,input.edi,input.fs_base,&mut *h)?;",
		},
		{
			name:  "sub_00053420",
			extra: "edx,edi",
			source: `pub fn sub_00053420<E: From<DivideError> + From<FrameError> + From<TargetError>>(
    edx: u32,
    ebx: u32,
    stack: u32,
    ebp: u32,
    esi: u32,
    edi: u32,
    fs_base: u32,
    host: &mut impl WordHost<Error = E>,
) -> Result<(u32, u32, u32), E> {`,
			want: "(h.cpu.eax,h.cpu.edx,h.cpu.edi) = oxidised::sub_00053420(input.edx,input.ebx,input.esp,input.ebp,input.esi,input.edi,input.fs_base,&mut *h)?;",
		},
		{
			name:   "sub_00013772",
			extra:  "esp",
			source: "pub fn sub_00013772(eax: u32, stack: u32) -> (u32, u32) {",
			want:   "(h.cpu.eax,h.cpu.esp) = oxidised::sub_00013772(input.eax,input.esp);",
		},
		{
			name: "read_indirect_u32_00146650",
			source: `pub fn read_indirect_u32_00146650<E>(
    mut read: impl FnMut(u32, u8) -> Result<u32, E>,
) -> Result<u32, E> {`,
			want: "h.cpu.eax = oxidised::read_indirect_u32_00146650(|p, w| oxidised::Memory::read(&mut *h, p, w))?;",
		},
		{
			name:  "sub_000120a3",
			extra: "ecx,edx,ebx,ebp,esi,edi,esp",
			source: `pub fn sub_000120a3<E: From<DivideError> + From<FrameError> + From<TargetError>>(
    eax: u32,
    ecx: u32,
    edx: u32,
    ebx: u32,
    stack: u32,
    ebp: u32,
    esi: u32,
    edi: u32,
    fs_base: u32,
    host: &mut impl WordHost<Error = E>,
) -> Result<(u32, u32, u32, u32, u32, u32, u32, u32), E> {`,
			want: "(h.cpu.eax,h.cpu.ecx,h.cpu.edx,h.cpu.ebx,h.cpu.ebp,h.cpu.esi,h.cpu.edi,h.cpu.esp) = " +
				"oxidised::sub_000120a3(input.eax,input.ecx,input.edx,input.ebx,input.esp,input.ebp,input.esi,input.edi,input.fs_base,&mut *h)?;",
		},
	} {
		t.Run(tt.name, func(t *testing.T) {
			got, err := invocation(tt.name, tt.extra, tt.source)
			if err != nil || got != "let input = *h.cpu; "+tt.want {
				t.Fatalf("invocation = %q, %v", got, err)
			}
		})
	}
}

func TestABIFormatting(t *testing.T) {
	source := `  pub fn entry
	<E : From <FrameError> ,>(
		mut edx : u32,
		host : & mut ( impl Host < Error = E > + WideMemory ),
	) -> Result < ( u32, u32, ), E, > {`
	got, err := invocation("group::entry", "esi", source)
	want := "let input = *h.cpu; (h.cpu.eax,h.cpu.esi) = oxidised::group::entry(input.edx,&mut *h)?;"
	if err != nil || got != want {
		t.Fatalf("invocation = %q, %v, want %q", got, err, want)
	}
}

func TestABIRejectsUnknownShapes(t *testing.T) {
	const pair = "pub fn entry(stack: u32) -> (u32, u32) {"
	const triple = "pub fn entry(stack: u32) -> (u32, u32, u32) {"
	for _, tt := range []struct {
		caseName, extra, source string
	}{
		{"renamed input", "", "pub fn entry(handle: u32) -> u32 {"},
		{"XMM word", "", "pub fn entry(xmm0_0: u32) -> u32 {"},
		{"GS base", "", "pub fn entry(gs_base: u32) -> u32 {"},
		{"duplicate input", "", "pub fn entry(eax: u32, eax: u32) -> u32 {"},
		{"missing argument", "", "pub fn entry(eax: u32,, ecx: u32) -> u32 {"},
		{"unknown host bound", "", "pub fn entry<E>(host: &mut (impl WordHost<Error = E> + Other)) -> Result<u32, E> {"},
		{"unknown error bound", "", "pub fn entry<E: From<Other>>(memory: &mut impl Memory<Error = E>) -> Result<u32, E> {"},
		{"unbound error type", "", "pub fn entry<E>(eax: u32) -> Result<u32, E> {"},
		{"wrong reader", "", "pub fn entry<E>(read: impl FnMut(u32, u32) -> Result<u32, E>) -> Result<u32, E> {"},
		{"unknown register", "st0", pair},
		{"duplicate EAX", "eax", pair},
		{"duplicate extra", "edi,edi", triple},
		{"ESP before another result", "esp,edi", triple},
		{"absent ESP value", "esp", "pub fn entry(stack: u32) -> u32 {"},
		{"absent result metadata", "", pair},
		{"non-word result", "edi", "pub fn entry() -> (u32, Extended) {"},
		{"unbalanced result", "edi", "pub fn entry() -> (u32, u32 {"},
	} {
		t.Run(tt.caseName, func(t *testing.T) {
			if got, err := invocation("entry", tt.extra, tt.source); err == nil {
				t.Fatalf("accepted %q", got)
			}
		})
	}
}
