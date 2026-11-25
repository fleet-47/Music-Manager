// The shape of the architecture description. `architecture.ts` holds the data, `view.ts` draws it,
// and `deno task build` writes `architecture.html`, a single file that opens in any browser.
// To change the picture, edit `architecture.ts` and build again; do not edit the HTML.

/** Where a module sits, top to bottom on the page. */
export type Layer = "screen" | "pipeline" | "store" | "modules" | "outside";

/** What the rebuild does to a module. */
export type Status = "new" | "rewritten" | "adapted" | "kept" | "outside";

export interface Module {
  /** Short stable name, used by flows. */
  id: string;
  name: string;
  /** The crate it lives in; empty for things outside the app. */
  crate: string;
  layer: Layer;
  status: Status;
  /** The build lane that owns it; empty when no lane touches it. */
  lane: string;
  /** One sentence: what it is for. */
  role: string;
  /** Its interface: every call a caller makes, in plain words. */
  calls: string[];
  /** What it keeps to itself. */
  hides: string[];
  /** What it must never depend on or know about. */
  neverKnows: string[];
  /** Spec sections that define it. */
  spec: string[];
}

export interface Flow {
  from: string;
  to: string;
  /** What passes along it. */
  carries: string;
}

export interface Rule {
  title: string;
  text: string;
}

export interface Lane {
  id: string;
  crates: string[];
  /** Lanes whose crates this one compiles against. */
  after: string[];
  builds: string;
}

export interface StateGroup {
  name: string;
  /** Durable state is in the store's file; session state lasts one run of the app. */
  kind: "durable" | "session";
  fields: string[];
}

export interface SongState {
  name: string;
  /** "main" states are the path a song normally takes; "side" states branch off it. */
  kind: "main" | "side";
  meaning: string;
}

export interface Architecture {
  title: string;
  updated: string;
  summary: string;
  rules: Rule[];
  modules: Module[];
  flows: Flow[];
  songStates: SongState[];
  state: StateGroup[];
  lanes: Lane[];
}
