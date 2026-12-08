// A fake `bun` for the UI tests: the same behavior on Linux, macOS and
// Windows. `bun` (sh) and `bun.cmd` run this file with Node's built-in type
// stripping (Node 22.18+; CI uses 24). It never touches the
// network and only edits the `package.json` of the folder it runs in.
//
//   install                      prints a line
//   add [--dev|--optional|--peer] <name[@range]>...   adds to package.json
//   remove <name>...             removes from every dependency section
//   update [<name>...]           prints a line (versions stay as declared)
//   outdated                     prints Bun's table for two fixed packages
import fs from "node:fs";
import path from "node:path";

type Manifest = Record<string, Record<string, string> | string | boolean | undefined>;

const SECTIONS: Record<string, string> = {
  "--dev": "devDependencies",
  "--optional": "optionalDependencies",
  "--peer": "peerDependencies",
};
const ALL = ["dependencies", "devDependencies", "peerDependencies", "optionalDependencies"];

const OUTDATED = `\
┌──────────────────┬─────────┬─────────┬─────────┐
│ Package          │ Current │ Update  │ Latest  │
├──────────────────┼─────────┼─────────┼─────────┤
│ typescript (dev) │ 5.4.0   │ 5.4.5   │ 5.6.2   │
├──────────────────┼─────────┼─────────┼─────────┤
│ react            │ 18.2.0  │ 18.2.0  │ 19.0.0  │
└──────────────────┴─────────┴─────────┴─────────┘
`;

const file = path.join(process.cwd(), "package.json");

function read(): Manifest {
  return JSON.parse(fs.readFileSync(file, "utf8")) as Manifest;
}

function write(manifest: Manifest): void {
  fs.writeFileSync(file, `${JSON.stringify(manifest, null, 2)}\n`);
}

/** `name@range` -> [name, range]; a scope's leading `@` is not a separator. */
function split(spec: string): [string, string] {
  const at = spec.lastIndexOf("@");
  return at > 0 ? [spec.slice(0, at), spec.slice(at + 1)] : [spec, "^1.0.0"];
}

const [command, ...rest] = process.argv.slice(2);
const flags = rest.filter((a) => a.startsWith("--"));
const names = rest.filter((a) => !a.startsWith("--"));

switch (command) {
  case "install":
    process.stdout.write("installed 3 packages\n");
    break;
  case "add": {
    const manifest = read();
    const section = SECTIONS[flags.find((f) => f in SECTIONS) ?? ""] ?? "dependencies";
    const deps = (manifest[section] ??= {}) as Record<string, string>;
    for (const spec of names) {
      const [name, range] = split(spec);
      deps[name] = range;
    }
    write(manifest);
    process.stdout.write(`added: ${names.join(" ")}\n`);
    break;
  }
  case "remove": {
    const manifest = read();
    for (const name of names) {
      for (const section of ALL) {
        const deps = manifest[section] as Record<string, string> | undefined;
        if (deps) Reflect.deleteProperty(deps, name);
      }
    }
    write(manifest);
    process.stdout.write(`removed: ${names.join(" ")}\n`);
    break;
  }
  case "update":
    process.stdout.write(`updated: ${names.join(" ") || "everything"}\n`);
    break;
  case "outdated":
    process.stdout.write(OUTDATED);
    break;
  default:
    process.stderr.write(`fake bun: unknown command ${String(command)}\n`);
    process.exit(2);
}
