// Checks the icon allowlist (docs/M6-DESIGN.md, "Icons"): what is on disk
// matches the list, every file carries its license header, and every source
// is recorded in THIRD_PARTY_LICENSES.md. Pure: icons.test.ts feeds it the
// real files and also feeds it broken ones to prove it complains.

export interface ThirdPartyIcon {
  /** Our path, e.g. `src/ui/icons/vendor/x.svg`. */
  path: string;
  /** Upstream repository, e.g. `github.com/owner/repo`. */
  upstream: string;
  /** The exact upstream commit the file was copied at. */
  commit: string;
  /** The file's path in the upstream repository. */
  sourcePath: string;
  license: string;
  /** True when we changed the file; the file must then say so. */
  modified: boolean;
}

export interface Allowlist {
  lucide: { package: string; version: string; license: string; icons: string[] };
  /** File names in `src/ui/ferrule/`. */
  ferrule: string[];
  thirdParty: ThirdPartyIcon[];
}

export interface IconInventory {
  /** File names found in `src/ui/ferrule/`. */
  ferruleFiles: Record<string, string>;
  /** Contents of copied third-party icon files by path. */
  thirdPartyFiles: Record<string, string>;
  /** Every `*.svg` file under `src/ui/` that is not in `ferruleFiles` or a third-party path. */
  strayFiles: string[];
  /** Names of the Lucide icons the code imports. */
  lucideImports: string[];
  /** Names of the Lucide icons present in the installed package. */
  lucideInstalled: string[];
  licensesText: string;
}

const FERRULE_HEADER =
  /^<!--\s*Copyright\s+\d{4}\s+The Ferrule contributors\..*Apache License, Version 2\.0/s;

/** Human-readable problems; an empty list means the allowlist holds. */
export function checkAllowlist(allowlist: Allowlist, found: IconInventory): string[] {
  const problems: string[] = [];
  const listed = new Set(allowlist.ferrule);

  for (const name of Object.keys(found.ferruleFiles)) {
    if (!listed.has(name)) problems.push(`src/ui/ferrule/${name} is not on the allowlist`);
  }
  for (const name of allowlist.ferrule) {
    const content = found.ferruleFiles[name];
    if (content === undefined) {
      problems.push(`allowlisted src/ui/ferrule/${name} does not exist`);
    } else if (!FERRULE_HEADER.test(content)) {
      problems.push(`src/ui/ferrule/${name} lacks the Ferrule copyright and license header`);
    }
  }
  for (const path of found.strayFiles)
    problems.push(`${path} is an icon file that is not on the allowlist`);

  const lucide = new Set(allowlist.lucide.icons);
  for (const name of found.lucideImports) {
    if (!lucide.has(name))
      problems.push(`the code imports Lucide icon ${name}, which is not on the allowlist`);
  }
  for (const name of allowlist.lucide.icons) {
    if (!found.lucideImports.includes(name))
      problems.push(`Lucide icon ${name} is allowlisted but not used`);
    if (!found.lucideInstalled.includes(name))
      problems.push(`Lucide icon ${name} is not in lucide-static`);
  }
  if (allowlist.lucide.icons.length > 0) {
    const text = found.licensesText;
    if (!text.includes("lucide-static"))
      problems.push("THIRD_PARTY_LICENSES.md has no lucide-static entry");
    if (!text.includes(allowlist.lucide.version)) {
      problems.push(
        `THIRD_PARTY_LICENSES.md does not record lucide-static ${allowlist.lucide.version}`,
      );
    }
    if (
      !text.includes("ISC License") ||
      !text.includes("Permission to use, copy, modify, and/or distribute")
    ) {
      problems.push("THIRD_PARTY_LICENSES.md lacks the full Lucide (ISC) license text");
    }
  }
  if (allowlist.ferrule.length > 0 && !found.licensesText.includes("src/ui/ferrule/")) {
    problems.push("THIRD_PARTY_LICENSES.md does not say that src/ui/ferrule/ is original artwork");
  }

  for (const icon of allowlist.thirdParty) {
    const content = found.thirdPartyFiles[icon.path];
    if (content === undefined) {
      problems.push(`allowlisted ${icon.path} does not exist`);
      continue;
    }
    if (!/^<!--[^>]*Copyright/s.test(content) && !/^\s*\/\*[^]*?Copyright/.test(content)) {
      problems.push(`${icon.path} lacks its original copyright header`);
    }
    if (icon.modified && !/modified/i.test(content.slice(0, 600))) {
      problems.push(`${icon.path} is marked modified but the file does not say so`);
    }
    const text = found.licensesText;
    if (!/^[0-9a-f]{40}$/.test(icon.commit))
      problems.push(`${icon.path}: the upstream commit is not a full hash`);
    for (const needle of [icon.upstream, icon.commit, icon.sourcePath]) {
      if (!text.includes(needle))
        problems.push(`THIRD_PARTY_LICENSES.md does not record ${needle} (for ${icon.path})`);
    }
  }
  return problems;
}
