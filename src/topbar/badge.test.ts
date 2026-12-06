import { describe, expect, it } from "vitest";

import { BADGE_COLORS, badgeIndex, projectInitials } from "./badge";

describe("projectInitials", () => {
  it("takes the first letter of the first two words", () => {
    expect(projectInitials("react-ts")).toBe("RT");
    expect(projectInitials("my_app")).toBe("MA");
    expect(projectInitials("one two three")).toBe("OT");
    expect(projectInitials("3d printer")).toBe("3P");
  });

  it("takes the first two letters of a single word, or its one letter", () => {
    expect(projectInitials("ferrule")).toBe("FE");
    expect(projectInitials("a")).toBe("A");
  });

  it("works on letters outside ASCII without splitting a character", () => {
    expect(projectInitials("Äpfel Birne")).toBe("ÄB");
    expect(projectInitials("日本語")).toBe("日本");
  });

  it("gives nothing for a name without letters or digits", () => {
    expect(projectInitials("")).toBe("");
    expect(projectInitials("---")).toBe("");
  });
});

describe("badgeIndex", () => {
  it("is always one of the badge colors and the same for the same name", () => {
    for (const name of ["react-ts", "ferrule", "a", "", "日本語", "x".repeat(500)]) {
      const index = badgeIndex(name);
      expect(Number.isInteger(index)).toBe(true);
      expect(index).toBeGreaterThanOrEqual(0);
      expect(index).toBeLessThan(BADGE_COLORS);
      expect(badgeIndex(name)).toBe(index);
    }
  });

  it("uses more than one color across different names", () => {
    const used = new Set(Array.from({ length: 40 }, (_, i) => badgeIndex(`project-${String(i)}`)));
    expect(used.size).toBeGreaterThan(1);
  });
});
