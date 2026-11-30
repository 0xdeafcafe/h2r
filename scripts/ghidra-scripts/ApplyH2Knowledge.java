// Applies what `h2 ghidra export` wrote (docs/apps/cli/ghidra.md) to the open
// program: the functions the repo's analyser finds, names (namespace h2),
// signatures with custom storage, plate and EOL comments naming the Rust
// owner, docs and prune state, data labels, data types and bookmarks.
//
// Idempotent: a second run changes nothing. Nothing a person did is
// overwritten: a USER_DEFINED name or signature stays, and our comment text
// sits between two marker lines, so text around them is left alone.
//
// Arguments: <knowledge.json> [counts.txt]. The counts are printed and, when
// a path is given, written there as `key=value` lines.
// @category h2recomp
import java.io.File;
import java.io.FileReader;
import java.io.PrintWriter;
import java.io.Reader;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.TreeMap;

import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import com.google.gson.JsonParser;

import ghidra.app.script.GhidraScript;
import ghidra.program.model.address.Address;
import ghidra.program.model.data.ArrayDataType;
import ghidra.program.model.data.ByteDataType;
import ghidra.program.model.data.CategoryPath;
import ghidra.program.model.data.DataType;
import ghidra.program.model.data.DataTypeConflictHandler;
import ghidra.program.model.data.DataTypeManager;
import ghidra.program.model.data.FloatDataType;
import ghidra.program.model.data.IntegerDataType;
import ghidra.program.model.data.PointerDataType;
import ghidra.program.model.data.ShortDataType;
import ghidra.program.model.data.SignedByteDataType;
import ghidra.program.model.data.StructureDataType;
import ghidra.program.model.data.Undefined1DataType;
import ghidra.program.model.data.Undefined2DataType;
import ghidra.program.model.data.Undefined4DataType;
import ghidra.program.model.data.UnsignedIntegerDataType;
import ghidra.program.model.data.UnsignedShortDataType;
import ghidra.program.model.data.VoidDataType;
import ghidra.program.model.lang.Register;
import ghidra.program.model.listing.BookmarkType;
import ghidra.program.model.listing.CommentType;
import ghidra.program.model.listing.Function;
import ghidra.program.model.listing.Listing;
import ghidra.program.model.listing.ParameterImpl;
import ghidra.program.model.listing.ReturnParameterImpl;
import ghidra.program.model.listing.Variable;
import ghidra.program.model.listing.VariableStorage;
import ghidra.program.model.pcode.Varnode;
import ghidra.program.model.symbol.Namespace;
import ghidra.program.model.symbol.SourceType;
import ghidra.program.model.symbol.Symbol;
import ghidra.program.model.symbol.SymbolTable;

public class ApplyH2Knowledge extends GhidraScript {
	private static final int VERSION = 1;
	private static final String BEGIN = "--- h2 (h2 ghidra build) ---";
	private static final String END = "--- end h2 ---";

	private final Map<String, Integer> counts = new TreeMap<>();
	private SymbolTable symtab;
	private Listing listing;
	private DataTypeManager dtm;
	private Namespace h2;

	/** What to write at each address, in the order the export lists it. */
	private final Map<Long, List<String>> notes = new TreeMap<>();
	private final Map<Long, List<String>> bookmarks = new TreeMap<>();
	/** Addresses a primary name was chosen for in this run: later names are second labels. */
	private final Set<Long> claimed = new HashSet<>();

	private void count(String key) {
		counts.merge(key, 1, Integer::sum);
	}

	private Address addr(long a) {
		return toAddr(a);
	}

	private boolean mapped(Address a) {
		return a != null && currentProgram.getMemory().contains(a);
	}

	private static String hex(long a) {
		return String.format("0x%06x", a);
	}

	/** A name Ghidra accepts: no spaces, and no `:`, which means a namespace. */
	private static String symbolName(String s) {
		String t = s.replaceAll("[^A-Za-z0-9_@$?.]", "_");
		return t.isEmpty() ? "_" : t;
	}

	private void note(long a, String line) {
		notes.computeIfAbsent(a, k -> new ArrayList<>()).add(line);
	}

	private void bookmark(long a, String category, String text) {
		bookmarks.computeIfAbsent(a, k -> new ArrayList<>()).add(category + "\t" + text);
	}

	@Override
	public void run() throws Exception {
		String[] args = getScriptArgs();
		if (args.length < 1) {
			throw new IllegalArgumentException(
				"usage: ApplyH2Knowledge.java <knowledge.json> [counts.txt]");
		}
		JsonObject root;
		try (Reader r = new FileReader(args[0])) {
			root = JsonParser.parseReader(r).getAsJsonObject();
		}
		int version = root.get("version").getAsInt();
		if (version != VERSION) {
			throw new IllegalArgumentException("knowledge.json is version " + version +
				"; this script reads version " + VERSION + " (rebuild with h2 ghidra build)");
		}
		symtab = currentProgram.getSymbolTable();
		listing = currentProgram.getListing();
		dtm = currentProgram.getDataTypeManager();
		h2 = symtab.getOrCreateNameSpace(currentProgram.getGlobalNamespace(), "h2",
			SourceType.IMPORTED);

		for (JsonElement n : root.getAsJsonArray("notes")) {
			println("export note: " + n.getAsString());
		}

		applyStructs(root.getAsJsonArray("structs"), new CategoryPath("/h2/guest"));
		applyStructs(root.getAsJsonArray("tags"), new CategoryPath("/h2/tags"));
		applyFunctions(root.getAsJsonArray("functions"));
		applyPoints(root.getAsJsonArray("points"));
		applyLibraries(root.getAsJsonArray("libraries"));
		applyLabels(root.getAsJsonArray("labels"));
		applyOwners(root.getAsJsonArray("owners"));
		applyDocs(root.getAsJsonArray("docs"));
		writeNotes();
		writeBookmarks();
		report(args.length > 1 ? args[1] : null);
	}

	// ----------------------------------------------------------- data types

	private DataType scalar(String ty) {
		switch (ty) {
			case "u8":
				return ByteDataType.dataType;
			case "i8":
				return SignedByteDataType.dataType;
			case "u16":
				return UnsignedShortDataType.dataType;
			case "i16":
				return ShortDataType.dataType;
			case "u32":
			case "datum":
				return UnsignedIntegerDataType.dataType;
			case "i32":
				return IntegerDataType.dataType;
			case "f32":
				return FloatDataType.dataType;
			default:
				return Undefined1DataType.dataType;
		}
	}

	/** Two dwords: a tag reference's group word and datum, or a data reference. */
	private DataType pair(CategoryPath cat, String name, String first, String second) {
		DataType have = dtm.getDataType(cat, name);
		if (have != null) {
			return have;
		}
		StructureDataType st = new StructureDataType(cat, name, 8, dtm);
		st.replaceAtOffset(0, UnsignedIntegerDataType.dataType, 4, first, null);
		st.replaceAtOffset(4, UnsignedIntegerDataType.dataType, 4, second, null);
		return dtm.addDataType(st, DataTypeConflictHandler.REPLACE_HANDLER);
	}

	private void applyStructs(JsonArray all, CategoryPath cat) {
		Map<String, JsonObject> byName = new HashMap<>();
		for (JsonElement e : all) {
			JsonObject s = e.getAsJsonObject();
			byName.put(s.get("name").getAsString(), s);
		}
		Set<String> done = new HashSet<>();
		String key = cat.getName().equals("tags") ? "tags" : "structs";
		for (String name : byName.keySet().stream().sorted().toList()) {
			define(name, byName, done, cat, key, new HashSet<>());
		}
	}

	private DataType define(String name, Map<String, JsonObject> byName, Set<String> done,
			CategoryPath cat, String key, Set<String> open) {
		String safe = symbolName(name);
		if (done.contains(name) || !open.add(name)) {
			return dtm.getDataType(cat, safe);
		}
		JsonObject s = byName.get(name);
		if (s == null) {
			return null;
		}
		int size = s.get("size").getAsInt();
		StructureDataType st = new StructureDataType(cat, safe, size, dtm);
		for (JsonElement fe : s.getAsJsonArray("fields")) {
			JsonObject f = fe.getAsJsonObject();
			int offset = f.get("offset").getAsInt();
			int bytes = f.get("size").getAsInt();
			int n = f.get("count").getAsInt();
			String ty = f.get("ty").getAsString();
			String of = f.has("of") ? f.get("of").getAsString() : null;
			DataType dt;
			switch (ty) {
				case "ref":
					dt = pair(cat, "h2_tag_reference", "group", "datum");
					break;
				case "data":
					dt = pair(cat, "h2_tag_data", "size", "address");
					break;
				case "struct":
					dt = of == null ? null : define(of, byName, done, cat, key, open);
					break;
				case "block": {
					if (of == null) {
						dt = null;
						break;
					}
					DataType child = define(of, byName, done, cat, key, open);
					String bname = symbolName(of) + "_block";
					dt = dtm.getDataType(cat, bname);
					if (dt == null && child != null) {
						StructureDataType b = new StructureDataType(cat, bname, 8, dtm);
						b.replaceAtOffset(0, UnsignedIntegerDataType.dataType, 4, "count", null);
						b.replaceAtOffset(4, new PointerDataType(child, 4, dtm), 4, "address", null);
						dt = dtm.addDataType(b, DataTypeConflictHandler.REPLACE_HANDLER);
					}
					break;
				}
				case "bytes":
					dt = bytes > 0 ? new ArrayDataType(Undefined1DataType.dataType, bytes, 1) : null;
					break;
				default: {
					DataType base = scalar(ty);
					dt = n > 1 ? new ArrayDataType(base, n, base.getLength()) : base;
				}
			}
			if (dt == null || dt.getLength() <= 0 || offset + dt.getLength() > size) {
				count("struct_fields_skipped");
				continue;
			}
			String fname = f.get("name").getAsString();
			String text = f.has("text") ? f.get("text").getAsString() : null;
			try {
				st.replaceAtOffset(offset, dt, dt.getLength(), fname, text);
			}
			catch (Exception ex) {
				try {
					st.replaceAtOffset(offset, dt, dt.getLength(), fname + "_" + hex(offset), text);
				}
				catch (Exception ex2) {
					count("struct_fields_skipped");
				}
			}
		}
		DataType added = dtm.addDataType(st, DataTypeConflictHandler.REPLACE_HANDLER);
		done.add(name);
		count(key);
		return added;
	}

	// ------------------------------------------------------------ functions

	private Function ensureFunction(Address a) {
		Function f = listing.getFunctionAt(a);
		if (f != null) {
			return f;
		}
		try {
			if (listing.getInstructionAt(a) == null) {
				disassemble(a);
			}
			f = createFunction(a, null);
		}
		catch (Exception e) {
			f = null;
		}
		if (f != null) {
			count("functions_created");
		}
		return f;
	}

	private void applyFunctions(JsonArray all) {
		for (JsonElement e : all) {
			JsonObject o = e.getAsJsonObject();
			long start = o.get("start").getAsLong();
			Address a = addr(start);
			count("functions");
			if (!mapped(a)) {
				count("functions_outside_image");
				continue;
			}
			Function f = ensureFunction(a);
			if (f == null) {
				count("functions_not_created");
				continue;
			}
			long end = o.get("end").getAsLong();
			String prune = o.get("prune").getAsString();
			String line = "extent " + hex(start) + ".." + hex(end) + ", found by " +
				o.get("source").getAsString() + " in " + o.get("section").getAsString();
			note(start, line);
			if (prune.equals("dropped")) {
				StringBuilder by = new StringBuilder();
				if (o.has("dropped_by")) {
					for (JsonElement b : o.getAsJsonArray("dropped_by")) {
						by.append(by.length() == 0 ? "" : ", ").append(hex(b.getAsLong()));
					}
				}
				note(start, "lift: dropped" + (by.length() == 0 ? "" : " (with " + by + ")") +
					": the lifted image has no body for it");
				bookmark(start, "h2 pruned", "dropped from the lift");
				count("functions_dropped");
			}
			else {
				note(start, "lift: kept");
			}
		}
	}

	// --------------------------------------------------------------- names

	private boolean inH2(Symbol s) {
		return s.getParentNamespace() != null && s.getParentNamespace().getID() == h2.getID();
	}

	/**
	 * Names the address `name` in namespace h2. The first name this run gives
	 * an address is its primary one unless a user-defined name or a loader
	 * name holds it; every other name is a second label.
	 */
	private void name(Address a, String rawName, boolean second) {
		String name = symbolName(rawName);
		Symbol primary = symtab.getPrimarySymbol(a);
		Long key = a.getOffset();
		if (!second && primary != null && primary.getName().equals(name) && inH2(primary)) {
			claimed.add(key);
			count("names_unchanged");
			return;
		}
		boolean ours = !second && !claimed.contains(key) && (primary == null ||
			primary.getSource() == SourceType.DEFAULT || primary.getSource() == SourceType.ANALYSIS ||
			inH2(primary));
		Function f = listing.getFunctionAt(a);
		try {
			if (ours && f != null) {
				f.getSymbol().setNameAndNamespace(name, h2, SourceType.IMPORTED);
				claimed.add(key);
				count("names_set");
				return;
			}
			Symbol s = symtab.createLabel(a, name, h2, SourceType.IMPORTED);
			if (ours) {
				if (!s.isPrimary()) {
					s.setPrimary();
				}
				claimed.add(key);
				count("names_set");
			}
			else {
				count("names_aliased");
			}
		}
		catch (Exception e) {
			try {
				String unique = name + "_" + hex(a.getOffset()).substring(2);
				if (ours && f != null) {
					f.getSymbol().setNameAndNamespace(unique, h2, SourceType.IMPORTED);
					claimed.add(key);
				}
				else {
					symtab.createLabel(a, unique, h2, SourceType.IMPORTED);
				}
				count("names_made_unique");
			}
			catch (Exception e2) {
				count("names_failed");
			}
		}
	}

	private Register register(String loc) {
		return currentProgram.getRegister(loc.toUpperCase());
	}

	private VariableStorage storage(String loc) throws Exception {
		if (loc.startsWith("stack ")) {
			int n = Integer.parseInt(loc.substring(6).trim());
			return new VariableStorage(currentProgram, 4 + 4 * n, 4);
		}
		Register r = register(loc);
		if (r == null) {
			throw new IllegalArgumentException("no register " + loc);
		}
		// The low float of an XMM register, else the register's own width.
		int size = loc.startsWith("xmm") ? 4 : r.getMinimumByteSize();
		return new VariableStorage(currentProgram, new Varnode(r.getAddress(), size));
	}

	private DataType typeFor(String loc, VariableStorage st) {
		if (loc.startsWith("xmm")) {
			return FloatDataType.dataType;
		}
		switch (st.size()) {
			case 1:
				return Undefined1DataType.dataType;
			case 2:
				return Undefined2DataType.dataType;
			default:
				return Undefined4DataType.dataType;
		}
	}

	private void signature(Function f, JsonObject p) {
		if (!p.get("sig_read").getAsBoolean()) {
			return;
		}
		if (f.getSignatureSource() == SourceType.USER_DEFINED) {
			count("signatures_kept_user");
			return;
		}
		try {
			List<Variable> params = new ArrayList<>();
			for (JsonElement ae : p.getAsJsonArray("args")) {
				JsonObject a = ae.getAsJsonObject();
				String loc = a.get("loc").getAsString();
				VariableStorage st = storage(loc);
				params.add(new ParameterImpl(symbolName(a.get("name").getAsString()),
					typeFor(loc, st), st, currentProgram, SourceType.IMPORTED));
			}
			Variable ret;
			if (p.get("ret").isJsonNull()) {
				ret = new ReturnParameterImpl(VoidDataType.dataType, VariableStorage.VOID_STORAGE,
					currentProgram);
			}
			else {
				String loc = p.get("ret").getAsString();
				VariableStorage st = storage(loc);
				ret = new ReturnParameterImpl(typeFor(loc, st), st, currentProgram);
			}
			f.updateFunction(null, ret, params, Function.FunctionUpdateType.CUSTOM_STORAGE, true,
				SourceType.IMPORTED);
			f.setStackPurgeSize(p.get("pop").getAsInt());
			count("signatures");
		}
		catch (Exception e) {
			println("signature of " + f.getName() + " not applied: " + e.getMessage());
			count("signatures_failed");
		}
	}

	private String describe(JsonObject p) {
		StringBuilder sb = new StringBuilder();
		sb.append(p.get("name").getAsString());
		if (p.get("sig_read").getAsBoolean()) {
			sb.append("(");
			boolean first = true;
			for (JsonElement ae : p.getAsJsonArray("args")) {
				JsonObject a = ae.getAsJsonObject();
				sb.append(first ? "" : ", ").append(a.get("name").getAsString()).append(": ")
					.append(a.get("loc").getAsString());
				first = false;
			}
			sb.append(")");
			if (!p.get("ret").isJsonNull()) {
				sb.append(" -> ").append(p.get("ret").getAsString());
			}
			sb.append(", callee pops ").append(p.get("pop").getAsInt());
		}
		else {
			sb.append(": convention not read");
		}
		if (p.get("hot").getAsBoolean()) {
			sb.append(", hot");
		}
		if (p.get("class").getAsString().equals("optional")) {
			sb.append(", optional");
		}
		return sb.toString();
	}

	private void applyPoints(JsonArray all) {
		for (JsonElement e : all) {
			JsonObject p = e.getAsJsonObject();
			long at = p.get("addr").getAsLong();
			Address a = addr(at);
			count("points");
			if (!mapped(a)) {
				count("points_outside_image");
				continue;
			}
			boolean site = p.get("kind").getAsString().equals("site");
			Function f = site ? null : ensureFunction(a);
			name(a, p.get("name").getAsString(), false);
			for (JsonElement al : p.getAsJsonArray("aliases")) {
				name(a, al.getAsString(), true);
			}
			if (f != null) {
				signature(f, p);
			}
			note(at, (site ? "site " : "point ") + describe(p));
			note(at, "doc: " + p.get("doc").getAsString());
			bookmark(at, site ? "h2 site" : "h2 point", p.get("name").getAsString());
		}
	}

	private void applyLibraries(JsonArray all) {
		for (JsonElement e : all) {
			JsonObject l = e.getAsJsonObject();
			long at = l.get("addr").getAsLong();
			Address a = addr(at);
			count("libraries");
			if (!mapped(a)) {
				count("libraries_outside_image");
				continue;
			}
			boolean function = l.get("kind").getAsString().equals("Function");
			if (function) {
				ensureFunction(a);
			}
			name(a, l.get("name").getAsString(), false);
			note(at, "xdk: " + l.get("library").getAsString() + " " + l.get("name").getAsString() +
				" (build " + l.get("xdk_version").getAsInt() + (l.get("ltcg").getAsBoolean() ? ", ltcg" : "") +
				")");
		}
	}

	private void applyLabels(JsonArray all) {
		for (JsonElement e : all) {
			JsonObject l = e.getAsJsonObject();
			long at = l.get("addr").getAsLong();
			Address a = addr(at);
			count("labels");
			if (!mapped(a)) {
				count("labels_outside_image");
				continue;
			}
			name(a, l.get("name").getAsString(), false);
			note(at, l.get("kind").getAsString() + " " + l.get("name").getAsString() + ": " +
				l.get("doc").getAsString());
		}
	}

	private void applyOwners(JsonArray all) {
		for (JsonElement e : all) {
			JsonObject o = e.getAsJsonObject();
			long at = o.get("addr").getAsLong();
			count("owners");
			StringBuilder sb = new StringBuilder("rust: ");
			String feature = o.get("feature").getAsString();
			String label = o.get("label").getAsString();
			sb.append(feature);
			if (!label.isEmpty()) {
				sb.append("/").append(label);
			}
			sb.append(" ").append(o.get("kind").getAsString());
			if (o.get("replaces_guest").getAsBoolean()) {
				sb.append(", replaces the guest body");
			}
			if (o.get("replaced").getAsBoolean()) {
				sb.append(", replaced in every boot profile");
			}
			if (o.has("source")) {
				sb.append(" [").append(o.get("source").getAsString()).append("]");
			}
			JsonArray profiles = o.getAsJsonArray("profiles");
			if (profiles.size() > 0) {
				sb.append(" (");
				for (int i = 0; i < profiles.size(); i++) {
					sb.append(i == 0 ? "" : ", ").append(profiles.get(i).getAsString());
				}
				sb.append(")");
			}
			note(at, sb.toString());
			bookmark(at, "h2 owner", feature + (label.isEmpty() ? "" : "/" + label));
		}
	}

	private void applyDocs(JsonArray all) {
		for (JsonElement e : all) {
			JsonObject d = e.getAsJsonObject();
			String line = d.get("path").getAsString() + ":" + d.get("line").getAsInt() + "  " +
				d.get("heading").getAsString();
			for (JsonElement ae : d.getAsJsonArray("addrs")) {
				long at = ae.getAsLong();
				count("doc_headings");
				note(at, "docs: " + line);
				bookmark(at, "h2 docs", line);
			}
		}
	}

	// ---------------------------------------------------- comments, bookmarks

	private static String merge(String existing, String block) {
		String wrapped = BEGIN + "\n" + block + "\n" + END;
		if (existing == null || existing.isEmpty()) {
			return wrapped;
		}
		int b = existing.indexOf(BEGIN);
		int e = existing.indexOf(END);
		if (b >= 0 && e > b) {
			return existing.substring(0, b) + wrapped + existing.substring(e + END.length());
		}
		return existing + "\n" + wrapped;
	}

	private void writeNotes() {
		for (Map.Entry<Long, List<String>> en : notes.entrySet()) {
			Address a = addr(en.getKey());
			if (!mapped(a)) {
				continue;
			}
			// A function's entry, or data, takes a plate comment; an instruction
			// inside a function takes an end-of-line one.
			boolean eol = listing.getFunctionAt(a) == null && listing.getInstructionAt(a) != null;
			CommentType type = eol ? CommentType.EOL : CommentType.PLATE;
			List<String> seen = new ArrayList<>();
			for (String line : en.getValue()) {
				if (!seen.contains(line)) {
					seen.add(line);
				}
			}
			String block = String.join("\n", seen);
			String have = listing.getComment(type, a);
			String next = merge(have, block);
			if (!next.equals(have)) {
				listing.setComment(a, type, next);
				count(eol ? "comments_eol" : "comments_plate");
			}
		}
	}

	private void writeBookmarks() {
		for (Map.Entry<Long, List<String>> en : bookmarks.entrySet()) {
			Address a = addr(en.getKey());
			if (!mapped(a)) {
				continue;
			}
			// One bookmark per address and category: join what several say.
			Map<String, List<String>> byCategory = new TreeMap<>();
			for (String s : en.getValue()) {
				int tab = s.indexOf('\t');
				byCategory.computeIfAbsent(s.substring(0, tab), k -> new ArrayList<>())
					.add(s.substring(tab + 1));
			}
			for (Map.Entry<String, List<String>> c : byCategory.entrySet()) {
				List<String> unique = new ArrayList<>();
				for (String t : c.getValue()) {
					if (!unique.contains(t)) {
						unique.add(t);
					}
				}
				currentProgram.getBookmarkManager().setBookmark(a, BookmarkType.NOTE, c.getKey(),
					String.join("; ", unique));
				count("bookmarks");
			}
		}
	}

	private void report(String countsPath) throws Exception {
		StringBuilder sb = new StringBuilder();
		for (Map.Entry<String, Integer> en : counts.entrySet()) {
			sb.append(en.getKey()).append('=').append(en.getValue()).append('\n');
		}
		println("h2 knowledge applied:\n" + sb);
		if (countsPath != null) {
			try (PrintWriter w = new PrintWriter(new File(countsPath))) {
				w.print(sb);
			}
		}
	}
}
