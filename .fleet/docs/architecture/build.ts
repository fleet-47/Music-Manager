// Builds `architecture.html`: bundles `view.ts` (with `architecture.ts`) for the browser and
// puts the result into `template.html`. Run with `deno task build` from this folder.

const here = new URL(".", import.meta.url);
const bundled = await Deno.makeTempFile({ suffix: ".js" });

const bundle = await new Deno.Command(Deno.execPath(), {
  args: ["bundle", "--platform", "browser", "-o", bundled, new URL("view.ts", here).pathname],
  stdout: "inherit",
  stderr: "inherit",
}).output();
if (!bundle.success) Deno.exit(bundle.code);

const script = await Deno.readTextFile(bundled);
await Deno.remove(bundled);
if (script.includes("</script")) {
  console.error("The bundled script contains a closing script tag and cannot be inlined.");
  Deno.exit(1);
}

const template = await Deno.readTextFile(new URL("template.html", here));
const out = new URL("architecture.html", here);
await Deno.writeTextFile(out, template.replace("/*APP*/", () => script));
console.log(`wrote ${out.pathname}`);
