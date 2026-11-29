// The reports crates/apps/h2-web/src/report.rs sends back, as the page
// reads them. Field names match the Rust structs' serde names.

export interface Section { name: string; flags: string; va: number; vsize: number }
export interface Library { name: string; version: string }

export interface XbeReport {
  path: string;
  title_id: string;
  title_name: string;
  version: number;
  kind: string;
  base: number;
  entry: number;
  size_of_image: number;
  sections: Section[];
  libraries: Library[];
}

export interface MapReport {
  path: string;
  bytes: number;
  name: string;
  kind: string;
  scenario: string;
  tags: number;
  groups: [string, number][];
}

export interface Problem { path: string; error: string }

export interface DiscReport {
  source: "iso" | "folder";
  partition_offset: number;
  files: number;
  xbe: XbeReport | null;
  maps: MapReport[];
  problems: Problem[];
}

export interface TagRow { group: string; name: string }

/** Halo 2's retail title ID. Any other disc still reads; the page says so. */
export const HALO2_TITLE_ID = "4D530064";

export const hex = (n: number) => `0x${n.toString(16).padStart(8, "0")}`;
