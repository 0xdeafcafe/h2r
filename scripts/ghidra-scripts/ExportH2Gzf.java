// Writes the open program as a Ghidra archive (.gzf), the file `h2 ghidra
// build` leaves beside the project (docs/apps/cli/ghidra.md). Argument: the
// output path. The archive holds bytes of the disc, so it stays under disc/.
// @category h2recomp
import java.io.File;

import ghidra.app.script.GhidraScript;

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
		// A .gzf is the program's packed domain file.
		out.delete();
		currentProgram.getDomainFile().packFile(out, monitor);
		if (!out.isFile()) {
			throw new IllegalStateException("the Ghidra archive was not written to " + out);
		}
		println("wrote " + out + " (" + out.length() + " bytes)");
	}
}
