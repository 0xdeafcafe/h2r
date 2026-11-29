// Writes the open program as a Ghidra archive (.gzf), the file `h2 ghidra
// build` leaves beside the project (docs/tools/ghidra.md). Argument: the
// output path. The archive holds bytes of the disc, so it stays under disc/.
// @category h2recomp
import java.io.File;

import ghidra.app.script.GhidraScript;
import ghidra.app.util.exporter.GzfExporter;

public class ExportH2Gzf extends GhidraScript {
	@Override
	public void run() throws Exception {
		String[] args = getScriptArgs();
		if (args.length < 1) {
			throw new IllegalArgumentException("usage: ExportH2Gzf.java <out.gzf>");
		}
		File out = new File(args[0]);
		File parent = out.getAbsoluteFile().getParentFile();
		if (parent != null) {
			parent.mkdirs();
		}
		if (!new GzfExporter().export(out, currentProgram, null, monitor)) {
			throw new IllegalStateException("the Ghidra archive was not written to " + out);
		}
		println("wrote " + out + " (" + out.length() + " bytes)");
	}
}
