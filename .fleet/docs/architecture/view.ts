// Draws the architecture description into the page. Runs in the browser; built into
// `architecture.html` by `deno task build`.

import { architecture as A } from "./architecture.ts";
import type { Layer, Module } from "./model.ts";

type Child = Node | string;

function h(tag: string, attrs: Record<string, string> = {}, ...children: Child[]): HTMLElement {
  const el = document.createElement(tag);
  for (const [key, value] of Object.entries(attrs)) el.setAttribute(key, value);
  for (const child of children) el.append(child);
  return el;
}

const LAYERS: { id: Layer; title: string; note: string }[] = [
  { id: "screen", title: "Screen", note: "draws the state, sends commands" },
  { id: "pipeline", title: "Pipeline", note: "moves songs through the stages" },
  { id: "store", title: "Store", note: "the one source of truth" },
  { id: "modules", title: "Modules", note: "take what they need, return what they found" },
  { id: "outside", title: "Outside the app", note: "" },
];

const byId = new Map(A.modules.map((m) => [m.id, m]));
let chosen: string | null = null;
let laneFilter = "";

function related(id: string): Set<string> {
  const ids = new Set<string>([id]);
  for (const flow of A.flows) {
    if (flow.from === id) ids.add(flow.to);
    if (flow.to === id) ids.add(flow.from);
  }
  return ids;
}

function card(m: Module, lit: Set<string> | null): HTMLElement {
  const classes = ["mod", `s-${m.status}`];
  if (chosen === m.id) classes.push("chosen");
  if (lit && !lit.has(m.id)) classes.push("dim");
  if (laneFilter && m.lane !== laneFilter) classes.push("dim");
  const el = h(
    "button",
    { class: classes.join(" "), type: "button", "data-id": m.id },
    h("span", { class: "mod-name" }, m.name),
    h("span", { class: "mod-crate" }, m.crate || " "),
  );
  if (m.status !== "outside") el.append(h("span", { class: `tag t-${m.status}` }, m.status));
  el.addEventListener("click", () => {
    chosen = chosen === m.id ? null : m.id;
    draw();
  });
  return el;
}

function list(title: string, items: string[]): Child[] {
  if (!items.length) return [];
  return [h("h4", {}, title), h("ul", {}, ...items.map((item) => h("li", {}, item)))];
}

function detail(m: Module): HTMLElement {
  const out = A.flows.filter((f) => f.from === m.id);
  const into = A.flows.filter((f) => f.to === m.id);
  const name = (id: string) => byId.get(id)?.name ?? id;
  return h(
    "aside",
    { class: "detail" },
    h("h3", {}, m.name),
    h("p", { class: "meta" }, [m.crate, m.lane ? `lane: ${m.lane}` : "", m.spec.length ? `spec: ${m.spec.join(", ")}` : ""].filter(Boolean).join(" · ")),
    h("p", {}, m.role),
    ...list("Its interface", m.calls),
    ...list("Keeps to itself", m.hides),
    ...list("Never knows", m.neverKnows),
    ...list("Calls", out.map((f) => `${name(f.to)}: ${f.carries}`)),
    ...list("Called by", into.map((f) => `${name(f.from)}: ${f.carries}`)),
  );
}

function diagram(): HTMLElement {
  const lit = chosen ? related(chosen) : null;
  const rows: Child[] = [];
  for (const layer of LAYERS) {
    const mods = A.modules.filter((m) => m.layer === layer.id);
    rows.push(
      h(
        "div",
        { class: `layer l-${layer.id}` },
        h("div", { class: "layer-head" }, h("b", {}, layer.title), h("span", {}, layer.note)),
        h("div", { class: "layer-mods" }, ...mods.map((m) => card(m, lit))),
      ),
    );
    if (layer.id === "screen") {
      rows.push(h("div", { class: "band" }, h("span", {}, "commands ▼"), h("span", {}, "▲ the state"), h("i", {}, "the only two things that cross")));
    }
  }
  return h("div", { class: "diagram" }, ...rows);
}

function lanesBar(): HTMLElement {
  const bar = h("div", { class: "lanes-bar" }, h("span", {}, "Show a lane:"));
  for (const lane of ["", ...A.lanes.map((l) => l.id)]) {
    const b = h("button", { type: "button", class: lane === laneFilter ? "on" : "" }, lane || "all");
    b.addEventListener("click", () => {
      laneFilter = lane;
      draw();
    });
    bar.append(b);
  }
  return bar;
}

function table(head: string[], rows: Child[][]): HTMLElement {
  return h(
    "div",
    { class: "tablewrap" },
    h(
      "table",
      {},
      h("tr", {}, ...head.map((t) => h("th", {}, t))),
      ...rows.map((r) => h("tr", {}, ...r.map((c) => h("td", {}, c)))),
    ),
  );
}

function draw(): void {
  const root = document.getElementById("app");
  if (!root) return;
  const picked = chosen ? byId.get(chosen) : undefined;
  root.replaceChildren(
    h("header", {}, h("h1", {}, A.title), h("p", { class: "lede" }, A.summary), h("p", { class: "meta" }, `Target state. Last changed ${A.updated}. Source: architecture.ts beside this file.`)),
    h(
      "section",
      {},
      h("h2", {}, "The map"),
      h("p", { class: "note" }, "Choose a module to see its interface and what it talks to. Everything it does not talk to fades."),
      lanesBar(),
      h("div", { class: picked ? "split with-detail" : "split" }, diagram(), picked ? detail(picked) : h("aside", { class: "detail empty" }, "No module chosen.")),
    ),
    h("section", {}, h("h2", {}, "The rules the map obeys"), h("div", { class: "rules" }, ...A.rules.map((r) => h("div", { class: "rule" }, h("b", {}, r.title), h("span", {}, r.text))))),
    h(
      "section",
      {},
      h("h2", {}, "A song's life"),
      h("div", { class: "life" }, ...A.songStates.filter((s) => s.kind === "main").flatMap((s, i) => [...(i ? [h("i", {}, "━▶")] : []), h("span", { class: "st" }, s.name)])),
      table(["State", "Meaning"], A.songStates.map((s) => [h("span", { class: s.kind === "main" ? "st" : "st side" }, s.name), s.meaning])),
    ),
    h(
      "section",
      {},
      h("h2", {}, "The state the screen watches"),
      h("p", { class: "note" }, "One value, read from the store in one go. Durable parts are in the store's file. Session parts last one run of the app and are never written to the file."),
      table(["Part", "Lasts", "Holds"], A.state.map((g) => [g.name, h("span", { class: `tag t-${g.kind}` }, g.kind), h("ul", {}, ...g.fields.map((f) => h("li", {}, f)))])),
    ),
    h(
      "section",
      {},
      h("h2", {}, "Build lanes"),
      h("p", { class: "note" }, "One lane per crate. A lane starts when the lanes it compiles against have finished."),
      table(["Lane", "Crates", "Starts after", "Builds"], A.lanes.map((l) => [h("b", {}, l.id), l.crates.join(", "), l.after.join(", ") || "nothing", l.builds])),
    ),
  );
}

draw();
