package main

import (
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
)

// Use temporary synthetic exports. Real tables contain private image data.
func TestOwnerTablePopulations(t *testing.T) {
	dir := t.TempDir()
	write := func(name, data string) {
		t.Helper()
		path := filepath.Join(dir, name)
		if err := os.MkdirAll(filepath.Dir(path), 0700); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(path, []byte(data), 0600); err != nil {
			t.Fatal(err)
		}
	}
	run := func(script string, args ...string) {
		t.Helper()
		cmd := exec.Command("bash", append([]string{filepath.Join("tables", script)}, args...)...)
		if b, err := cmd.CombinedOutput(); err != nil {
			t.Fatalf("%v\n%s", err, b)
		}
	}
	read := func(name string) string {
		t.Helper()
		b, err := os.ReadFile(filepath.Join(dir, "tables", name+".tsv"))
		if err != nil {
			t.Fatal(err)
		}
		return string(b)
	}
	write("target.txt", "00000001\n")
	write("symbols.tsv", "entry\tmodule\tmangled\tsignature\n00000001\tnetwork_session\tm\tf()\n")
	write("types.tsv", "type\tguest\tkind\tcrate\tfields\tfunctions\nNetworkSession\tc_network_session\thandle\tgroup\t1\t1\n")
	write("signatures.tsv", "entry\tstatus\tsymbol\n00000001\tapplied\tf\n")
	write("index.tsv", "entry\tsymbol\tcrate\tfile\tline\tcallees\n00000001\tf\tgroup\tcrates/group/src/lib.rs\t1\t\n")
	write("crates/runtime/src/lib.rs", "\n")
	write("crates/group/src/lib.rs", "pub fn f() {\n    let x = ViewA(fs_base);\n    let y = ViewB(other);\n}\n")
	write("view_fields.tsv", "record\toffset\tfield\tstorage\tpointee\tstatus\treader_ids\twriter_ids\treader_crates\twriter_crates\tread_sites\twrite_sites\n"+
		"ViewA\t0x28\tfield_28\tu32\t\tshared\t00000001,00000002\t00000001\tgroup\tgroup\t7\t4\n"+
		"ViewB\t0x28\tfield_28\tu32\t\tread_only\t00000002\t\tgroup\t\t9\t0\n")
	out := filepath.Join(dir, "tables")
	run("generate.sh", dir, filepath.Join(dir, "symbols.tsv"), out)
	legacy := read("fields")
	counted := filepath.Join(dir, "counted")
	run("generate.sh", "--counted", dir, filepath.Join(dir, "symbols.tsv"), counted)
	got, err := os.ReadFile(filepath.Join(counted, "fields.tsv"))
	if err != nil {
		t.Fatal(err)
	}
	var want strings.Builder
	for i, line := range strings.Split(strings.TrimSuffix(legacy, "\n"), "\n") {
		if len(strings.Split(line, "\t")) != 9 {
			t.Fatalf("unexpected legacy field %q", line)
		}
		want.WriteString(line + "\t")
		if i == 0 {
			want.WriteString("count")
		}
		want.WriteByte('\n')
	}
	if string(got) != want.String() || read("fields") != legacy {
		t.Fatal("counted schema must preserve the separate legacy export")
	}
	if owners := read("owners"); !strings.Contains(owners, "Kpcr\tViewA\t") || strings.Contains(owners, "ViewB") {
		t.Fatal(owners)
	}
	if got := read("ranked"); !strings.Contains(got, "Kpcr\t4\t11\t4\t11\t1\n") {
		t.Fatal(got)
	}
	write("region_sites.tsv", "entry\tinstruction\tregion\tview\toffset\twidth\taccess\ttarget\n"+
		"00000001\t\tobject\tViewA\t40\t4\trw\t1\n"+
		"00000001\t\tobject\tViewA\t40\t2\tr\t1\n"+
		"00000001\t\tobject\tViewA\t41\t1\tr\t1\n"+
		"00000001\t\tobject\tViewB\t40\t4\tr\t1\n"+
		"00000001\t\tobject\t\t\t4\tr\t1\n"+
		"00000001\t\tframe\tViewA\t40\t4\tr\t1\n"+
		"00000002\t\tobject\tViewA\t40\t4\tr\t0\n")
	run("sites.sh", dir, out)
	if got := read("object-coverage"); !strings.HasSuffix(got, "5\t1\t1\t1\t1\t1\n") {
		t.Fatal(got)
	}
}

func TestStorageKeepsUnknownRecordsUnclassified(t *testing.T) {
	tmp := t.TempDir()
	write := func(name, body string) string {
		path := filepath.Join(tmp, name)
		if err := os.WriteFile(path, []byte(body), 0600); err != nil {
			t.Fatal(err)
		}
		return path
	}
	limits := write("limits.rs", "pub const RETAIL: Self = Self {\n    actors: 256,\n};\n")
	header := "type\toriginal\tsize\tcrate\tside\tsource\n"
	aliases := "Other\tView1\t\t\t\tfile:1\nOther\tView2\t\t\t\tfile:2\n"
	owners := write("owners", header+aliases+"ActorDatum\tactor_datum\t2184\tsim-ai\tsimulation\tfile:3\n")
	got, err := exec.Command("awk", "-f", "tables/storage.awk", limits, owners).CombinedOutput()
	if err != nil {
		t.Fatalf("%v %s", err, got)
	}
	if !strings.Contains(string(got), strings.ReplaceAll(aliases, "\n", "\t\t\n")) || !strings.HasSuffix(string(got), "\tdatum_array\t256\n") {
		t.Fatal(string(got))
	}
}

func TestNativeOwnerEvidence(t *testing.T) {
	dir := t.TempDir()
	write := func(name, data string) string {
		t.Helper()
		path := filepath.Join(dir, name)
		if err := os.MkdirAll(filepath.Dir(path), 0700); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(path, []byte(data), 0600); err != nil {
			t.Fatal(err)
		}
		return path
	}
	script, err := filepath.Abs("tables/native.awk")
	if err != nil {
		t.Fatal(err)
	}
	write("crates/engine/sim-ai/src/actor/mod.rs", "pub const fn active() -> bool { true }\n")
	target := write("target", "00000001\n00000002\n")
	graph := write("graph", "entry\tmodule\tname\tbytes\tsection\tsource\twhy\tcallers\tslots\tinterior\trust\n"+
		"00000001\t\t\t\t\t\t\t\t\t\t00000001\n00000002\t\t\t\t\t\t\t\t\t\t00000003\n")
	ledger := write("ledger", "address\tsymbol\ttyped_owner\tshim\tpatch\tcommit\n"+
		"00000001\tactive\tcrates/engine/sim-ai/src/actor/mod.rs:active\tno\tp\t"+strings.Repeat("a", 40)+"\n")
	const row = "00000001\tsim-ai\tsim_ai::actor::active\t"
	const header = "entry\tcrate\trust_path\trevision\tstatus\tproof\n"
	for _, tc := range []struct {
		proof, want string
	}{
		{"", "unproved"},
		{row + "current\tproved\tcase-1\n", "proved"},
		{row + "stale\tproved\tcase-1\n", ""},
		{row + "current\tunproved\tcase-1\n", ""},
		{strings.Replace(row, "active", "other", 1) + "current\tproved\tcase-1\n", ""},
	} {
		missing := write("missing", "")
		proofs := write("proofs", header+tc.proof)
		cmd := exec.Command("awk", "-v", "rev=current", "-v", "unresolved="+missing, "-f", script, target, graph, ledger, proofs)
		cmd.Dir = dir
		out, err := cmd.CombinedOutput()
		if tc.want == "" {
			if err == nil {
				t.Fatalf("accepted %q", tc.proof)
			}
			continue
		}
		if err != nil || !strings.HasPrefix(string(out), row+tc.want+" ") || strings.Count(string(out), "\n") != 1 {
			t.Fatalf("%v: %s", err, out)
		}
		if b, err := os.ReadFile(missing); err != nil || !strings.HasPrefix(string(b), "00000002\t") {
			t.Fatalf("endpoint-only row lost: %v %s", err, b)
		}
	}
}

func TestFolderOwnership(t *testing.T) {
	input := filepath.Join(t.TempDir(), "modules.tsv")
	const header = "module\tcrate\tside\tevidence\n"
	const rows = "lib:actor_perception\tsim-ai\tsimulation\tfact\nactor_other\tsim-net\tsimulation\tfact\n"
	if err := os.WriteFile(input, []byte(header+rows), 0600); err != nil {
		t.Fatal(err)
	}
	cmd := exec.Command("awk", "-f", "tables/folders.awk", "tables/folders.tsv", input)
	out, err := cmd.CombinedOutput()
	if err != nil || !strings.HasSuffix(string(out), "\tperception\nactor_other\tsim-net\tsimulation\tfact\t\n") {
		t.Fatalf("%v: %s", err, out)
	}
}

func TestPreserveWideGeometry(t *testing.T) {
	dir := t.TempDir()
	write := func(name, data string) string {
		path := filepath.Join(dir, name+".tsv")
		if err := os.WriteFile(path, []byte(data), 0600); err != nil {
			t.Fatal(err)
		}
		return path
	}
	owners := write("owners", "type\toriginal\tsize\tcrate\tside\tsource\tstorage\tcapacity\n")
	fields := write("fields", "type\tfield\toffset\twidth\trust_type\tpointee\tsource\nWidePart\told\t6\t2\tu16\t\tinferred\nWidePart\tmaterial\t4\t2\tu16\t\ttags\n")
	for i := 0; i < 2; i++ {
		if b, err := exec.Command("bash", "tables/widen.sh", dir).CombinedOutput(); err != nil {
			t.Fatalf("%v: %s", err, b)
		}
	}
	data, err := os.ReadFile(fields)
	if err != nil || strings.Count(string(data), "\tlevel-geo\tGeometryLimits::Index\n") != 26 || strings.Count(string(data), "GeometryPart\tfirst_index\t6\t2\tu32\t\toverride:widen ") != 1 || strings.Contains(string(data), "\told\t") || !strings.Contains(string(data), "\tmaterial\t4\t2\tu16") {
		t.Fatalf("%v: %s", err, data)
	}
	sites := write("sites", "entry\tinstruction\tregion\tview\toffset\twidth\taccess\ttarget\n01\t02\tobject\tgeometry_part\t6\t4\tr\t1\n01\t03\tobject\tgeometry_part\t4\t2\tw\t1\n")
	b, err := exec.Command("awk", "-f", "tables/width-sites.awk", owners, fields, sites).CombinedOutput()
	if err != nil || strings.Count(string(b), "01\t02\tGeometryPart") != 2 || strings.Contains(string(b), "01\t03") {
		t.Fatalf("%v: %s", err, b)
	}
}

func TestRenderOwners(t *testing.T) {
	dir := t.TempDir()
	write := func(name, text string) {
		t.Helper()
		if err := os.WriteFile(filepath.Join(dir, name+".tsv"), []byte(text), 0600); err != nil {
			t.Fatal(err)
		}
	}
	read := func(name string) string {
		t.Helper()
		b, err := os.ReadFile(filepath.Join(dir, name+".tsv"))
		if err != nil {
			t.Fatal(err)
		}
		return string(b)
	}
	write("owners", "type\toriginal\tsize\tcrate\tside\tsource\tstorage\tcapacity\n"+
		"RenderPrimitiveList\tc_render_primitive_list\t\t\t\tsymbol\t\t\n"+
		"RenderModelDefinition\trender_model_definition\t132\tsim-tags\tshared\ttag\t\t\n"+
		"GeometryPart\tgeometry_part\t72\tlevel-geo\trenderer\tlayout\tembedded\t\n")
	write("fields", "type\tfield\toffset\twidth\trust_type\tpointee\tsource\textension\tparam\n"+
		"RenderModelDefinition\tsections\t36\t8\t[u8; 8]\t\ttag\t\t\n"+
		"RenderRecord\trender_model\t4\t4\tu32\tRenderModelDefinition\tlegacy\t\t\n"+
		"GeometryPart\tfirst_index\t6\t2\tu32\t\toverride:widen layout\tlevel-geo\tGeometryLimits::Index\n")
	run := func() ([]byte, error) { return exec.Command("bash", "tables/render.sh", dir).CombinedOutput() }
	if log, err := run(); err != nil {
		t.Fatalf("%v: %s", err, log)
	}
	owners, fields, globals := read("owners"), read("fields"), read("globals")
	variants := read("variants")
	if variants != "union\tvariant\nTagPayload\tShaderPayload\nTagPayload\tTemplatePayload\nTagPayload\tRenderModelDefinition\nTagPayload\tParticleModelPayload\nTagPayload\tParticlePayload\n" ||
		!strings.Contains(owners, "\nParticleModelPayload\ttag_PRTM\t220\t") ||
		!strings.Contains(owners, "\nParticlePayload\ttag_prt3\t188\t") {
		t.Fatal("wrong particle roots or tag payload variants")
	}
	for _, row := range []string{
		"ParticleModelPayload\tpadding_16\t22\t1\tu8\t\t",
		"ParticleModelPayload\tscale_y_function_address_low\t60\t2\tu16\t\t",
		"ParticlePayload\tparameters_count_byte_2\t22\t1\tu8\t\t",
		"ParticlePayload\tsize_input_bits\t60\t2\tu16\t\t",
		"RenderRecord\trender_model\t4\t4\tu32\t\t",
		"RenderModelDefinition\tsections_count\t36\t4\ti32\t\t",
		"RenderModelDefinition\tsections\t40\t4\tu32\tRenderModelSection\t",
		"GeometryPart\tkind\t0\t2\tu16\t\t",
		"GeometryPart\tfirst_index\t6\t2\tu32\t\toverride:widen layout\tlevel-geo\tGeometryLimits::Index",
		"TagEntry\tpayload\t8\t4\tu32\tTagPayload\t",
		"LodLevel\tthreshold\t6\t4\tf32\t\t",
		"RenderPartInfo\tplane\t24\t16\t[f32; 4]\t\t",
	} {
		if strings.Count(fields, "\n"+row) != 1 {
			t.Fatalf("expected one field matching %q", row)
		}
	}
	if strings.Contains(fields, "RenderModelDefinition\tsections\t36\t8\t") {
		t.Fatal("opaque block overlaps the count and pointer")
	}
	if strings.Count(owners, "\nc_render_primitive_list\t") != 0 || strings.Count(owners, "\nRenderPrimitiveList\tc_render_primitive_list\t24\t") != 1 ||
		!strings.Contains(fields, "RenderPrimitiveList\titems\t20\t4\tu32\tRenderPrimitive\t") ||
		!strings.Contains(globals, "004ba138\t27200\tRenderRecords\trecords\tarray\t32\t850\tRenderRecord\t") ||
		!strings.Contains(globals, "00485b28\t32\tRenderLodBias\tscales\tarray\t4\t8\tf32\t") ||
		!strings.Contains(globals, "004c1a48\t72\tRenderPrimitiveLists\theaders\theader_array\t24\t3\tRenderPrimitiveList\t") ||
		!strings.Contains(globals, "004b6288\t4\tTransparentGeometry\tnodes\tpointer\t\t\tRasterizerTransparentNode\t") {
		t.Fatal("missing or duplicate render bindings")
	}
	if log, err := run(); err != nil || owners != read("owners") || fields != read("fields") ||
		globals != read("globals") || variants != read("variants") {
		t.Fatalf("unstable generation %v: %s", err, log)
	}
	conflict := fields + "RenderPrimitiveList\tother\t20\t4\tu32\t\tconflict\t\t\n"
	write("fields", conflict)
	if _, err := run(); err == nil || read("fields") != conflict {
		t.Fatal("overwriting conflicting evidence")
	}
}

func TestRecordAllocationAndAliases(t *testing.T) {
	dir := t.TempDir()
	path := func(n string) string { return filepath.Join(dir, n+".tsv") }
	write := func(n, s string) {
		t.Helper()
		if err := os.WriteFile(path(n), []byte(s), 0600); err != nil {
			t.Fatal(err)
		}
	}
	read := func(n string) string {
		t.Helper()
		b, err := os.ReadFile(path(n))
		if err != nil {
			t.Fatal(err)
		}
		return string(b)
	}
	write("owners", "type\toriginal\tsize\tcrate\tside\tsource\tstorage\tcapacity\n"+
		"D3d\tD3D\t\td3d\tplatform\tsymbol\t\t\nGameTime\tViewA\t12\tsim-game\tsimulation\tview\tglobal\t\nGameTime\tViewB\t12\tsim-game\tsimulation\tview\tglobal\t\nBitstream\tc_bitstream\t\t\t\tsymbol\t\t\n")
	write("fields", "type\tfield\toffset\twidth\trust_type\tpointee\tsource\textension\tparam\n")
	run := func() error { return exec.Command("bash", "tables/records.sh", dir).Run() }
	if err := run(); err != nil {
		t.Fatal(err)
	}
	o, f := read("owners"), read("fields")
	if strings.Contains(o, "D3D") || strings.Count(o, "\t36\tsim-game") != 2 || strings.Count(f, "GameTime\tspeed\t12\t4\tf32") != 1 || !strings.Contains(f, "Bitstream\tpos\t16\t4\ti32") {
		t.Fatal(o, f)
	}
	if run() != nil || o != read("owners") || f != read("fields") {
		t.Fatal("unstable record generation")
	}
	write("fields", f+"Bitstream\tother\t17\t1\tu8\t\tconflict\t\t\n")
	if run() == nil {
		t.Fatal("overlap accepted")
	}
}

func TestFieldAccessorNames(t *testing.T) {
	run := func(rows string) (string, error) {
		cmd := exec.Command("awk", "-f", "tables/field-names.awk")
		cmd.Stdin = strings.NewReader("type\tfield\toffset\n" + rows)
		out, err := cmd.CombinedOutput()
		return string(out), err
	}
	got, err := run("TagSbspDecoratorsGroups\tset_index\t0\nTagSbspDecoratorsDecals\tset_index\t0\nT\tread_flags\t1\nT\tset_mask\t2\nT\treset_mask\t3\n")
	if err != nil || got != "type\tfield\toffset\nTagSbspDecoratorsGroups\tdecorator_set_index\t0\nTagSbspDecoratorsDecals\tdecorator_set_index\t0\nT\tfield_read_flags\t1\nT\tfield_set_mask\t2\nT\treset_mask\t3\n" {
		t.Fatalf("field names: %v %q", err, got)
	}
	if _, err := run("T\tread_flags\t1\nT\tfield_read_flags\t2\n"); err == nil {
		t.Fatal("accepted colliding field names")
	}
}

func TestReachableTagFields(t *testing.T) {
	dir := t.TempDir()
	file := func(n string) string { return filepath.Join(dir, n+".tsv") }
	put := func(n, body string) {
		t.Helper()
		if err := os.WriteFile(file(n), []byte(body), 0600); err != nil {
			t.Fatal(err)
		}
	}
	put("owners", "type\toriginal\tsize\tcrate\tside\tsource\tstorage\tcapacity\nScenario\tscenario\t8\tsim-tags\tshared\tsymbol\t\t\n")
	put("fields", "type\tfield\toffset\twidth\trust_type\tpointee\tsource\textension\tparam\nScenario\titems\t0\t8\t[u8; 8]\t\ttag\t\t\n")
	put("knowledge", "kind\tindex\trecord\tsize\tsource\tfield\toffset\twidth\tstorage\tcount\tof\n"+
		"tags\t0\ttag_scnr_nested\t10\tdefs\t\t\t\t\t\t\n"+
		"tags\t0\ttag_scnr_nested\t10\tdefs\ttype\t0\t2\tu16\t1\t\n"+
		"tags\t0\ttag_scnr_nested\t10\tdefs\tshader\t2\t8\tref\t1\t\n"+
		"tags\t1\ttag_scnr_items\t8\tdefs\t\t\t\t\t\t\n"+
		"tags\t1\ttag_scnr_items\t8\tdefs\tnested\t0\t8\tblock\t1\ttag_scnr_nested\n"+
		"tags\t2\ttag_scnr\t8\tdefs\t\t\t\t\t\t\n"+
		"tags\t2\ttag_scnr\t8\tdefs\titems\t0\t8\tblock\t1\ttag_scnr_items\n"+
		"tags\t3\ttag_unrelated\t8\tdefs\t\t\t\t\t\t\n")
	run := func() {
		t.Helper()
		if b, err := exec.Command("bash", "tables/tag-fields.sh", dir).CombinedOutput(); err != nil {
			t.Fatalf("%v %s", err, b)
		}
	}
	run()
	owners, fields := coverageRead(t, file("owners")), coverageRead(t, file("fields"))
	if !strings.Contains(fields, "TagScnrNested\tshader_group\t2\t4\tu32\t\t") || !strings.Contains(fields, "TagScnrNested\tshader_index\t6\t4\tu32\t\t") {
		t.Fatal(fields)
	}
	if strings.Contains(owners, "tag_unrelated") || strings.Contains(fields, "[u8; 8]") || !strings.Contains(fields, "Scenario\titems\t4\t4\tu32\tTagScnrItems\t") || !strings.Contains(fields, "TagScnrItems\tnested\t4\t4\tu32\tTagScnrNested\t") || !strings.Contains(fields, "TagScnrNested\tkind\t0\t2\tu16\t") {
		t.Fatal(owners, fields)
	}
	run()
	if owners != coverageRead(t, file("owners")) || fields != coverageRead(t, file("fields")) {
		t.Fatal("unstable tag generation")
	}
}

func TestEmbeddedFieldsAndArrayEvidence(t *testing.T) {
	dir := t.TempDir()
	path := func(n string) string { return filepath.Join(dir, n+".tsv") }
	put := func(n, text string) {
		t.Helper()
		if err := os.WriteFile(path(n), []byte(text), 0600); err != nil {
			t.Fatal(err)
		}
	}
	put("owners", "type\toriginal\tsize\tcrate\tside\tsource\tstorage\tcapacity\n"+
		"GameGlobals\tgame_globals\t4396\tsim-game\tsimulation\tfixture\tglobal\t\n"+
		"GameOptions\tgame_options\t308\tsim-game\tsimulation\tfixture\t\t\n"+
		"GameVariant\ts_game_variant\t88\tsim-game\tsimulation\tfixture\t\t\n")
	put("fields", "type\tfield\toffset\twidth\trust_type\tpointee\tsource\textension\tparam\n"+
		"GameOptions\tmode\t0\t4\tu32\t\tmode\t\t\nGameVariant\tflags\t72\t4\tu32\t\tflags\t\t\n")
	put("symbols", "entry\tmodule\tmangled\tsignature\n00000001\tcamera\tm\tf(struct s_observer_command *)\n")
	catalog := "kind\tindex\trecord\tsize\tsource\tfield\toffset\twidth\tstorage\tcount\tof\n" +
		"structs\t0\tTrack\t292\tcrates/engine/sim-ai/src/records/track.rs:3\t\t\t\t\t\t\n" +
		"structs\t0\tTrack\t292\tcrates/engine/sim-ai/src/records/track.rs:3\tobject\t64\t4\tu32\t1\t\n" +
		"structs\t1\tSquad\t152\tother.rs:1\t\t\t\t\t\t\n"
	put("knowledge", catalog)
	run := func() {
		t.Helper()
		for _, script := range []string{"records.sh", "datum.sh"} {
			if b, err := exec.Command("bash", "tables/"+script, dir, path("symbols")).CombinedOutput(); err != nil {
				t.Fatalf("%v %s", err, b)
			}
		}
	}
	run()
	owners, fields := coverageRead(t, path("owners")), coverageRead(t, path("fields"))
	if strings.Contains(owners, "SquadDatum") || !strings.Contains(owners, "TrackingDatum\tTrackingDatum\t292\tsim-ai\t") || !strings.Contains(owners, "\tdatum_array\t100\n") {
		t.Fatal(owners)
	}
	for _, want := range []string{"GameGlobals\toptions_mode\t8\t4", "GameGlobals\tvariant_flags\t388\t4", "ObserverCommand\tforward_y\t48\t4\tf32", "TrackingDatum\tobject\t64\t4", "TrackingDatum\tsalt\t0\t2"} {
		if !strings.Contains(fields, want) {
			t.Fatalf("missing %q in %s", want, fields)
		}
	}
	run()
	if owners != coverageRead(t, path("owners")) || fields != coverageRead(t, path("fields")) {
		t.Fatal("unstable projection")
	}
	put("knowledge", strings.ReplaceAll(catalog, "\t292\t", "\t288\t"))
	if exec.Command("bash", "tables/datum.sh", dir).Run() == nil || fields != coverageRead(t, path("fields")) {
		t.Fatal("stride conflict did not fail atomically")
	}
}

func TestPointerBindings(t *testing.T) {
	dir := t.TempDir()
	write := func(name, data string) {
		t.Helper()
		if err := os.WriteFile(filepath.Join(dir, name+".tsv"), []byte(data), 0600); err != nil {
			t.Fatal(err)
		}
	}
	read := func(name string) string {
		t.Helper()
		b, err := os.ReadFile(filepath.Join(dir, name+".tsv"))
		if err != nil {
			t.Fatal(err)
		}
		return string(b)
	}
	owners := "type\toriginal\tsize\tcrate\tside\tsource\tstorage\tcapacity\n"
	for _, name := range strings.Fields("Scenario GameGlobals GameEngineGlobals GameTime PlayerGlobals HkWorld HkSimulationIsland HkEntity NetworkSession RealVector3d Kpcr NetworkChannel NetworkObserver NetworkSessionPeer D3dCDevice D3dCMiniport HavokComponent HkRigidBody DamageOwner BehaviorState HkReferencedObject NetworkConnection Location NewHudPersistentDashlightState NewHudTemporaryUserState CollisionFeatureList ReplicationEntityManagerView StaticArrayAimAssistTarget64 HkClosestPointManifoldHkAgentContactPoint ReplicationEntityManager PlatformSoundMixbins HkTypedBroadPhaseHandlePair SpawnInfluencerProxyCollection SimulationEntityDatabase SimulationEntity TransportAddress PathLink StaticFlags32 XonlineUser WorkingPortalStack D3dvertexattributeformat GameStatborg StaticFlags255 StaticFlags4096 ClusterWorkingPortals SoundCacheDebugger") {
		owners += name + "\t" + name + "\t\t\t\tfixture\t\t\n"
	}
	owners += "CandyMonitorManager\tc_candy_monitor_manager\t\t\t\tfixture\t\t\n"
	for _, name := range []string{"OnlineTask", "Impact", "ParticleSystem", "ParticleEmitter", "ParticleLocation"} {
		owners += name + "\t" + name + "\t\t\t\tfixture\t\t\n"
	}
	owners += "AsyncQueueElement\ts_async_queue_element\t\t\t\tfixture\t\t\n"
	write("owners", owners)
	fields := "type\tfield\toffset\twidth\trust_type\tpointee\tsource\textension\tparam\nKpcr\tprcb\t32\t4\tu32\t\tfixture\t\t\n"
	fields += "TransportAddress\tlimit\t29786\t2\tu16\t\tview_fields.tsv:42\t\t\n"
	write("fields", fields)
	write("knowledge", "structs\t0\tAiGlobals\t884\tcrates/engine/sim-ai/src/records/ai_globals.rs:3\t\t\t\t\t\t\n"+
		"structs\t5\tScriptGlobals\t36\tcrates/engine/sim-ai/src/records/script_globals.rs:3\t\t\t\t\t\t\n"+
		"structs\t5\tScriptGlobals\t36\tcrates/engine/sim-ai/src/records/script_globals.rs:3\tpicked\t24\t12\tu32\t3\t\n"+
		"structs\t6\tHudUser\t108\tcrates/engine/sim-objects/src/damage_update.rs:89\t\t\t\t\t\t\n"+
		"structs\t6\tHudUser\t108\tcrates/engine/sim-objects/src/damage_update.rs:89\tshield\t0\t4\tf32\t1\t\n"+
		"structs\t1\tTagIndex\t28\tcrates/hooking/guest-layout/src/tag.rs:6\t\t\t\t\t\t\n"+
		"structs\t4\tDamageOwner\t12\tcrates/engine/sim-objects/src/projectile_detonate.rs:211\t\t\t\t\t\t\n"+
		"structs\t4\tDamageOwner\t12\tcrates/engine/sim-objects/src/projectile_detonate.rs:211\tplayer\t0\t4\tu32\t1\t\n"+
		"tags\t2\ttag_matg\t772\tdefs\t\t\t\t\t\t\n"+
		"tags\t3\ttag_hudg\t1160\tdefs\t\t\t\t\t\t\n")
	header := "address\tbytes\towner\tfield\tkind\tstride\tcount\trust_type\tsource\n"
	run := func() ([]byte, error) { return exec.Command("bash", "tables/bindings.sh", dir).CombinedOutput() }
	write("globals", header+"004d87f9\t1\tFixture\tbyte\tscalar\t\t\tu8\tfixture\n")
	if output, err := run(); err == nil || !strings.Contains(string(output), "overlapping global") || read("owners") != owners || read("fields") != fields {
		t.Fatalf("overlap was not rejected cleanly: %s", output)
	}
	write("globals", header)
	if output, err := run(); err != nil {
		t.Fatalf("%v: %s", err, output)
	}
	if strings.Contains(read("fields"), "TransportAddress\tlimit\t") {
		t.Fatal("inferred session field escaped the transport address extent")
	}
	for _, row := range []string{
		"HkClosestPointManifoldHkAgentContactPoint\tHkClosestPointManifoldHkAgentContactPoint\t48\t",
		"XonlineUser\tXonlineUser\t112\t", "StaticFlags32\tStaticFlags32\t4\t",
		"PathLink\tPathLink\t48\t", "HkTypedBroadPhaseHandlePair\tHkTypedBroadPhaseHandlePair\t8\t",
		"OnlineTask\tOnlineTask\t20\tsim-net\t", "Impact\tImpact\t160\t",
		"ParticleSystem\tParticleSystem\t84\t", "ParticleEmitter\tParticleEmitter\t76\t", "ParticleLocation\tParticleLocation\t52\t",
	} {
		if !strings.Contains(read("owners"), row) {
			t.Fatalf("missing element size %q", row)
		}
	}
	if !strings.Contains(read("globals"), "004d87f8\t4\tReplicationAllocatorHolderRoot\tvalue\tpointer\t\t\tReplicationAllocatorHolder\t") ||
		!strings.Contains(read("fields"), "Kpcr\tprcb\t32\t4\tu32\tProcessorControlBlock\t") {
		t.Fatal("missing pointer binding")
	}
	if !strings.Contains(read("globals"), "004d87d8\t4\tNetworkConnectionRoot\tvalue\tpointer\t\t\tNetworkConnection\t") ||
		!strings.Contains(read("owners"), "NetworkConnection\tNetworkConnection\t2428\tsim-net\tsimulation\t") ||
		strings.Contains(read("owners"), "ReliablePacketQueue\t") {
		t.Fatal("the RTT queue must share the connection owner")
	}
	for _, row := range []string{
		"004f55ec\t4\tTeamRelationsRoot\tvalue\tpointer\t\t\tTeamRelations\t",
		"005047f4\t4\tScriptGlobalsRoot\tvalue\tpointer\t\t\tScriptGlobals\t",
		"00510c4c\t4\tHudSeatGlobalsRoot\tvalue\tpointer\t\t\tHudSeatGlobals\t",
		"00510548\t1\tNetworkTimeOverride\tenabled\tscalar\t\t\tu8\t",
		"0051054c\t4\tNetworkTimeOverride\tmilliseconds\tscalar\t\t\tu32\t",
		"004e7408\t4\tRandomStreamRoot\tvalue\tpointer\t\t\tRandomStream\t",
		"004d8ba8\t128\tStorageQueue\torder\tarray\t4\t32\tu32\t",
		"004d8c28\t640\tStorageQueue\trequests\tarray\t20\t32\tStorageRequest\t",
		"004f55b4\t24\tScratchPool\tbuffers\tarray\t12\t2\tScratchBuffer\t",
		"0054e8e0\t12736\tLocalPlayerSlots\tslots\tarray\t3184\t4\tLocalPlayerSlot\t",
		"005233f0\t192\tFlareState\tended\tarray\t4\t48\tu32\t",
		"005234b4\t16\tFlareState\tlast_view_read\tarray\t4\t4\tu32\t",
	} {
		if !strings.Contains(read("globals"), row) {
			t.Fatalf("missing root %q", row)
		}
	}
	for _, row := range []string{
		"TeamRelations\ttimers\t4\t160\t[TeamRelationTimer; 8]",
		"StorageQueue\trequests\t128\t640\t[StorageRequest; 32]",
		"StorageRequest\tdata\t8\t8\t[u32; 2]",
		"KillVolumeState\tdisabled\t0\t32\t[u32; 8]",
		"PhysicsConstants\tvelocity_frame\t12\t12\t[f32; 3]",
		"LocalPlayerSlot\tname\t3100\t64\t[u16; 32]",
		"HkSingletonInitializer\tnext\t4\t4\tu32\tHkSingletonInitializer",
		"TeamRelations\tcount\t0\t2\ti16",
		"HudUser\tshield\t0\t4\tf32",
		"HkClosestPointManifoldHkAgentContactPoint\tcontact_id_word\t28\t4\tu32",
		"HkClosestPointManifoldHkAgentContactPoint\tdistance\t44\t4\tf32",
		"AntennaDatum\tvertices\t28\t672\t[AntennaVertex; 21]",
		"ReplicationEntityManager\tentities\t68\t8192\t[ReplicationEntitySlot; 1024]",
		"PlatformSoundMixbins\tbins\t0\t64\t[PlatformSoundMixbin; 8]",
		"PlatformSoundMixbins\tcount\t64\t4\tu32",
		"HkTypedBroadPhaseHandlePair\thandle_b\t4\t4\tu32",
		"SpawnInfluencerProxyCollection\tproxies\t4\t4096\t[SpawnInfluencerProxy; 128]",
		"SimulationEntityDatabase\tentities\t20\t32768\t[SimulationEntity; 1024]",
		"NetworkObserverChannel\taddress\t92\t20\tTransportAddress\t\t",
		"NetworkChannel\taddress\t112\t20\tTransportAddress\t\t",
		"AsyncQueueElement\ttask_id\t4\t4\tu32\t\t",
		"ActiveLightmap\tgroup_count\t128\t4\ti32\t\t",
		"GameEngineGlobals\tcandy_monitor\t2012\t800\tCandyMonitorManager\t\t",
		"CandyMonitorManager\tequipment\t0\t800\t[NetgameEquipmentState; 100]\t\t",
		"NetgameEquipmentState\tcountdown\t4\t2\ti16\t\t",
		"NetgameEquipmentState\tabandon_count\t6\t2\ti16\t\t",
		"TransportAddress\tport\t16\t2\tu16",
		"TransportAddress\tlength\t18\t2\ti16",
		"PathLink\tedge_flags\t44\t3\t[u8; 3]",
		"StaticFlags32\tbits\t0\t4\tu32",
		"WorkingPortalStack\tportals\t4\t27648\t[WorkingPortal; 256]",
		"WorkingPortalStack\tpoint_count\t27652\t4\tu32",
		"D3dvertexattributeformat\tattributes\t0\t256\t[VertexAttributeSlot; 16]",
		"GameStatborg\tplayers\t4\t448\t[StatborgPlayer; 16]",
		"GameStatborg\tteams\t452\t144\t[StatborgTeam; 8]",
		"StatborgTeam\tstats\t0\t18\t[i16; 9]",
		"StaticFlags255\twords\t0\t32\t[u32; 8]",
		"StaticFlags4096\twords\t0\t512\t[u32; 128]",
		"SoundCacheDebugger\treferenced\t0\t576\t[u32; 144]",
		"ClusterWorkingPortals\tmembership\t0\t64\t[u32; 16]",
		"ClusterWorkingPortals\tfirst_portal\t64\t1024\t[i16; 512]",
		"CollisionFeatureList\tspheres\t8\t8192\t[CollisionSphere; 256]",
		"CollisionFeatureList\tcylinders\t8200\t11264\t[CollisionCylinder; 256]",
		"CollisionFeatureList\tprisms\t19464\t27648\t[CollisionPrism; 256]",
		"ReplicationEntityManagerView\tentities\t36\t20480\t[ReplicationViewEntity; 1024]",
		"StaticArrayAimAssistTarget64\ttargets\t0\t6144\t[AimAssistTarget; 64]",
		"ClothDatum\tvertices\t32\t4608\t[ClothVertex; 128]",
		"HudUser\tdashlights\t44\t36\t[NewHudPersistentDashlightState; 9]",
		"NewHudPersistentDashlightState\tpulse_ticks\t0\t1\ti8",
		"NewHudPersistentDashlightState\tfade_ticks\t1\t1\ti8",
		"NewHudPersistentDashlightState\tpulse_level\t2\t1\ti8",
		"HudSeatGlobals\tcurrent_record\t444\t4\tu32\tNewHudTemporaryUserState",
		"TeamRelations\tpairs_b\t196\t32\t[u32; 8]",
		"ScriptGlobals\tpicked\t24\t12\t[u32; 3]",
		"HudSeatGlobals\tusers\t0\t432\t[HudUser; 4]",
		"HudSeatGlobals\tfade_step\t480\t4\tf32",
		"PlayerControlGlobals\tusers\t20\t592\t[UserControl; 4]",
		"UserControl\tyaw\t16\t4\tf32",
		"TrainingGlobals\tusers\t0\t1728\t[UserTraining; 4]",
		"TrainingGlobals\ttext_id\t1728\t4\tu32",
		"LightmapGroup\tplacements\t100\t4\tu32\tLightmapPlacement",
		"FirstPersonBlock\tweapons\t12\t8224\t[FirstPersonWeaponSlot; 2]",
		"ObjectFunctionVariables\towners\t640\t128\t[u32; 32]",
		"ScriptedHudGlobals\thelp_flash_tick\t4992\t4\tu32",
		"GameStateAllocator\tmethods\t0\t4\tu32\tAllocatorMethods",
	} {
		if !strings.Contains(read("fields"), row) {
			t.Fatalf("missing root field %q", row)
		}
	}
	for _, row := range []string{
		"004ed284\t4\tPlayerControlGlobalsRoot\tvalue\tpointer\t\t\tPlayerControlGlobals\t",
		"004687a8\t4\tVectorARoot\tvalue\tpointer\t\t\tRealVector3d\t",
		"0051e9c0\t4\tTrainingGlobalsRoot\tvalue\tpointer\t\t\tTrainingGlobals\t",
	} {
		if !strings.Contains(read("globals"), row) {
			t.Fatalf("missing pointer root %q", row)
		}
	}
	devices := 0
	for _, row := range strings.Split(read("owners"), "\n") {
		if cols := strings.Split(row, "\t"); len(cols) == 8 && cols[6] == "device" {
			devices++
			if cols[0] != "Nv2aRegisters" {
				t.Fatalf("ordinary record marked as MMIO: %s", cols[0])
			}
		}
	}
	if devices != 1 {
		t.Fatalf("expected one NV2A register block, got %d", devices)
	}
	for _, row := range []string{
		"DamageOwner\tplayer\t0\t4\tu32",
		"Location\tleaf\t0\t4\tu32",
		"Location\tcluster\t4\t2\ti16",
		"Location\tbsp\t6\t2\ti16",
		"NetworkConnection\tvtable\t0\t4\tu32",
		"NetworkConnection\tack_timestamp\t2396\t4\tu32",
		"NetworkConnection\tround_trip_ms\t2400\t4\tu32",
		"HkWorld\trelease_list\t276\t4\tu32\tHkEntitySlot",
		"HkSimulationIsland\tactive\t41\t1\tu8",
		"HkReferencedObject\treference_count\t6\t2\tu16",
		"HkReferencedObject\tsize_and_flags\t4\t2\tu16",
		"HkWorld\tinput_source\t204\t4\tu32\tHkWorldInputSource",
		"HkSimulationIsland\tinput\t152\t4\tu32\tHkWorldInputSource",
		"HavokComponent\tbodies\t112\t4\tu32\tHavokRigidBodyRecord",
		"OnlineTask\tsalt\t0\t2\tu16", "OnlineTask\tkind\t4\t4\tu32", "OnlineTask\tcontroller\t8\t4\tu32",
		"HsThreadDatum\tcurrent_frame\t16\t4\tu32\tHsStackFrame",
		"BehaviorState\tpayload\t12\t52\t[u8; 52]\t\tunion:per-state",
		"NetworkObserver\tchannels\t168\t19800\t[NetworkObserverChannel; 15]",
		"NetworkObserverChannel\ttransport_index\t12\t4\tu32",
		"D3dCDevice\tput\t0\t4\tu32\tD3dPushWord",
		"D3dCMiniport\tregisters\t0\t4\tu32\tNv2aRegisters",
		"CinematicScreenEffects\tnear_start\t228\t4\tf32",
	} {
		if !strings.Contains(read("fields"), row) {
			t.Fatalf("missing layout %s", row)
		}
	}
}

func TestUsageReport(t *testing.T) {
	dir := t.TempDir()
	var paths []string
	for i, data := range []string{
		"type\toriginal\tsize\tcrate\tside\tsource\tstorage\tcapacity\nThing\tDatum\t8\tgame\tsimulation\tfixture\tdatum_array\t16\nIo\tIo\t4\td3d\tplatform\tfixture\tdevice\t\n",
		"type\tfield\toffset\twidth\trust_type\tpointee\tsource\textension\tparam\nThing\tnext\t4\t4\tu32\tThing\tfixture\t\t\n",
		"type\tfield\toffset\twidth\treads\twrites\tpointee\tstatus\tfunctions\n" +
			"Datum\ta\t4\t4\t2\t3\tDatum\tdeclared from usage\t1\n" +
			"Thing\tb\t4\t2\t1\t1\t\tdeclared from usage\t1\n" +
			"Thing\tc\t4\t4\t1\t1\t\tconflicting widths\t1\n" +
			"Thing\td\t4\t4\t1\t1\tIo\tdeclared from usage\t1\n" +
			"Io\te\t0\t4\t1\t1\t\tdeclared from usage\t1\n",
	} {
		path := filepath.Join(dir, []string{"owners", "fields", "usage"}[i])
		if err := os.WriteFile(path, []byte(data), 0600); err != nil {
			t.Fatal(err)
		}
		paths = append(paths, path)
	}
	out, err := exec.Command("awk", "-f", "tables/usage.awk", paths[0], paths[1], paths[2]).CombinedOutput()
	if err != nil {
		t.Fatalf("%v: %s", err, out)
	}
	for _, want := range []string{"Datum\t4\t4\t5\tmatched\tThing\tnext\tThing", "\tunresolved\t", "\tconflicting widths\t", "\tpointer disagreement\t", "\tdevice\t"} {
		if !strings.Contains(string(out), want) {
			t.Fatalf("missing %q in %s", want, out)
		}
	}
}

func TestEmbeddedObservation(t *testing.T) {
	dir := t.TempDir()
	path := func(n string) string { return filepath.Join(dir, n) }
	put := func(n, s string) {
		t.Helper()
		if err := os.WriteFile(path(n), []byte(s), 0600); err != nil {
			t.Fatal(err)
		}
	}
	put("owners", "PropState\tprop_state\t\tsim-ai\tsimulation\tsymbol\t\t\nPropDatum\tprop_datum\t196\tsim-ai\tsimulation\tprop\tdatum_array\t1\nTrackingDatum\ttrack\t292\tsim-ai\tsimulation\ttrack\tdatum_array\t1\n")
	run := func() ([]byte, error) {
		return exec.Command("awk", "-v", "owners="+path("out"), "-f", "tables/observation.awk", path("owners"), path("fields")).CombinedOutput()
	}
	const code = "PropDatum\to94\t148\t4\tu32\t\tprop\t\t\nTrackingDatum\tobject\t64\t4\tu32\t\ttrack\t\t\nPropDatum\ttail\t194\t2\tu16\t\tprop\t\t\n"
	put("fields", code)
	b, err := run()
	if err != nil {
		t.Fatalf("%v %s", err, b)
	}
	for _, want := range []string{"PropDatum\tobservation\t88\t106\tPropState", "TrackingDatum\tobservation\t4\t106\tPropState", "PropState\tobject\t60\t4\tu32", "PropDatum\ttail\t194\t2"} {
		if strings.Count(string(b), want) != 1 {
			t.Fatalf("missing or duplicate %q in %s", want, b)
		}
	}
	for _, invalid := range []string{strings.Replace(code, "64\t4\tu32", "64\t4\tf32", 1), strings.Replace(code, "194\t2", "193\t2", 1)} {
		put("fields", invalid)
		if _, err := run(); err == nil {
			t.Fatal("accepted inconsistent observation")
		}
	}
}

func TestMessagePayloadProof(t *testing.T) {
	dir := t.TempDir()
	write := func(name, data string) string {
		t.Helper()
		path := filepath.Join(dir, name)
		if err := os.WriteFile(path, []byte(data), 0600); err != nil {
			t.Fatal(err)
		}
		return path
	}
	const header = "entry\tmodule\tmangled\tsignature\n"
	const decode = "public: static bool __stdcall c_network_message_ping::decode(class c_bitstream *, long, void *)"
	const decoder = "00001000\tnetwork_messages_test\t?decode@c_network_message_ping@@SG_NPAVc_bitstream@@JPAX@Z\t" + decode + "\n"
	const encoder = "00001010\tnetwork_messages_test\t?encode@c_network_message_ping@@SGXPAVc_bitstream@@JPBX@Z\tpublic: static void __stdcall c_network_message_ping::encode(class c_bitstream *, long, void const *)\n"
	const handler = "00001020\tnetwork_messages_test\t?handle_ping@c_network_message_handler@@QAEXJPBUs_network_message_ping@@@Z\tpublic: void c_network_message_handler::handle_ping(long, struct s_network_message_ping const *)\n"
	write("owners.tsv", "type\toriginal\nPing\ts_network_message_ping\n")
	request := write("wanted.tsv", "instructions\tentry\targument\tsignature\n4\t00001000\t3\t"+decode+"\n")
	const columns = "entry\targument\ttype\n"
	for _, tc := range []struct{ symbols, want string }{
		{decoder + encoder + handler, columns + "00001000\t3\tPing\n"},
		{decoder + handler, columns},
		{decoder + encoder, columns},
		{decoder + encoder + strings.ReplaceAll(handler, "message_ping", "message_pong"), columns},
	} {
		symbols := write("signatures.tsv", header+tc.symbols)
		cmd := exec.Command("bash", "tables/parameter-types.sh", request, symbols, dir, dir)
		if output, err := cmd.CombinedOutput(); err != nil {
			t.Fatalf("%v: %s", err, output)
		}
		got, err := os.ReadFile(filepath.Join(dir, "parameter-types.tsv"))
		if err != nil || string(got) != tc.want {
			t.Fatalf("got %q, %v, want %q", got, err, tc.want)
		}
	}
}
